// Stage downloaded release archives (in `artifacts/`, downloaded from the
// GitHub Release assets by the publish-npm workflow) into
// `bin/platforms/<key>/gpk-tui[.exe]` so the npm launcher can find them
// at publish time.
// Usage: node scripts/stage-npm-binaries.mjs [artifactsDir]
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const artifactsDir = process.argv[2] ?? 'artifacts';
const PLATFORMS = [
  'windows-x64', 'windows-x86', 'windows-arm64',
  'macos-x64', 'macos-arm64',
  'linux-x64', 'linux-x86', 'linux-arm64', 'linux-arm',
  'android-x64', 'android-x86', 'android-arm64', 'android-arm',
];

function walk(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, out);
    else out.push(full);
  }
  return out;
}

const files = walk(artifactsDir);
let staged = 0;
for (const platform of PLATFORMS) {
  const archive = files.find(
    (f) => f.includes(platform) && (f.endsWith('.zip') || f.endsWith('.tar.gz')),
  );
  if (!archive) {
    console.warn(`stage-npm-binaries: no archive for ${platform}, skipping`);
    continue;
  }
  const destDir = path.join('bin', 'platforms', platform);
  fs.mkdirSync(destDir, { recursive: true });
  const tmp = fs.mkdtempSync(path.join(destDir, '.extract-'));
  if (archive.endsWith('.zip')) {
    execFileSync('unzip', ['-oq', path.resolve(archive), '-d', tmp]);
  } else {
    execFileSync('tar', ['-xzf', path.resolve(archive), '-C', tmp]);
  }
  const isWindows = platform.startsWith('windows');
  const exeName = isWindows ? 'gpk-tui.exe' : 'gpk-tui';
  const found = walk(tmp).find((f) => path.basename(f) === exeName);
  if (!found) {
    throw new Error(`stage-npm-binaries: ${archive} does not contain ${exeName}`);
  }
  fs.copyFileSync(found, path.join(destDir, exeName));
  if (!isWindows) fs.chmodSync(path.join(destDir, exeName), 0o755);
  fs.rmSync(tmp, { recursive: true, force: true });
  staged += 1;
  console.log(`stage-npm-binaries: staged ${platform}`);
}
if (staged === 0) {
  throw new Error(`stage-npm-binaries: no platform archives found under ${artifactsDir}`);
}
console.log(`stage-npm-binaries: ${staged} platform(s) staged`);
