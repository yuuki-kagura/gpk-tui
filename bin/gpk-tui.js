#!/usr/bin/env node
// Launcher for the npm package: picks the prebuilt `gpk-tui` binary for
// the current platform/arch staged under `platforms/<key>/` at publish
// time (see scripts/stage-npm-binaries.mjs and the release workflow),
// then spawns it with inherited stdio so the TUI behaves exactly like
// running the binary directly.
const { spawnSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const ARCH = { x64: 'x64', arm64: 'arm64', arm: 'arm', ia32: 'x86' };
const OS = {
  win32: 'windows',
  darwin: 'macos',
  linux: 'linux',
  android: 'android',
};

function platformKey() {
  const os = OS[process.platform];
  const arch = ARCH[process.arch];
  if (!os || !arch) return null;
  return `${os}-${arch}`;
}

function main() {
  const key = platformKey();
  if (!key) {
    console.error(`gpk-tui: unsupported platform ${process.platform}/${process.arch}`);
    process.exit(1);
  }
  const exeName = process.platform === 'win32' ? 'gpk-tui.exe' : 'gpk-tui';
  const binary = path.join(__dirname, 'platforms', key, exeName);
  if (!fs.existsSync(binary)) {
    console.error(
      `gpk-tui: no binary bundled for ${key} (looked for ${binary}).\n` +
        'Install from a GitHub Release or build from source: cargo run --release',
    );
    process.exit(1);
  }
  const result = spawnSync(binary, process.argv.slice(2), { stdio: 'inherit' });
  if (result.error) {
    console.error(`gpk-tui: failed to run ${binary}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.signal) {
    process.kill(process.pid, result.signal);
    return;
  }
  process.exit(result.status ?? 1);
}

main();
