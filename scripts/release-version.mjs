// Bump the version in package.json, package-lock.json, Cargo.toml and
// Cargo.lock to the semantic-release version. Invoked by
// @semantic-release/exec as `prepareCmd`:
//   node scripts/release-version.mjs ${nextRelease.version}
import fs from 'node:fs';

const version = process.argv[2];
if (!version || !/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error(`release-version: invalid version "${version ?? ''}"`);
  process.exit(1);
}

function edit(file, fn) {
  if (!fs.existsSync(file)) return; // e.g. no package-lock.json (bun.lock repo)
  const before = fs.readFileSync(file, 'utf8');
  const after = fn(before);
  if (after !== before) fs.writeFileSync(file, after);
}

// package.json: top-level "version" only.
edit('package.json', (text) => text.replace(/("version"\s*:\s*")[^"]+(")/, `$1${version}$2`));

// package-lock.json (when present): root package version.
edit('package-lock.json', (text) =>
  text.replace(/("name"\s*:\s*"gpk-tui"[\s\S]{0,200}?"version"\s*:\s*")[^"]+(")/, `$1${version}$2`),
);

// Cargo.toml [package] version.
edit('Cargo.toml', (text) => {
  const pkg = text.indexOf('[package]');
  if (pkg < 0) return text;
  const head = text.slice(0, pkg);
  const tail = text.slice(pkg).replace(/^version = "[^"]+"/m, `version = "${version}"`);
  return head + tail;
});

// Cargo.lock: version of the gpk-tui package entry.
edit('Cargo.lock', (text) =>
  text.replace(/(name = "gpk-tui"\nversion = )"[^"]+"/, `$1"${version}"`),
);

console.log(`release-version: set version ${version}`);
