# 🍒 gpk-tui

Terminal UI for selective cherry-pick workflows in Git repositories that are
managed with long-lived branches: expand From-To ranges and merge commits
into an ordered list of commits, preview everything, then replay that
history onto a fresh branch cut from the latest integration branch.

<p align="center">
  <img src="assets/screenshots/cherry-pick.png" alt="gpk-tui Cherry-pick tab with source/base/new branch fields, a From-To item, a merge item, and the grouped commit preview" width="100%">
</p>

## Screenshots

### Graph

![gpk-tui Graph tab showing a colored commit lane graph with branch decorations, HEAD marker, and merge points](assets/screenshots/graph.png)

### Settings

![gpk-tui Settings tab showing language, remote branches, ask-before-push, blocked-pull behavior, Emoji icon style, and log display options](assets/screenshots/settings.png)

### About

![gpk-tui About tab showing version 0.1.0, author Tachibana Shin, AGNU GPL v3 license, and GitHub links](assets/screenshots/about.png)

## Install

- GitHub Packages (once a release is published):
  `bun add -g @yuuki-kagura/gpk-tui`
  — the package bundles the prebuilt binary for your platform and
  `gpk-tui` runs it. (No npmjs.com release exists; the only package
  registry used is GitHub Packages.)
- GitHub Releases: download `gpk-tui-<tag>-<platform>` (raw binary) or the
  matching `.zip`/`.tar.gz` archive for Windows/macOS/Linux (x86_64, x86,
  ARM64/ARM), Android (Termux/`adb shell`), and iOS static libraries.
- From source: see below.

## Build and run

```powershell
cargo build
cargo test
cargo run -- .
cargo run -- --check   # print resolved config path/language without the TUI
cargo run -- --snapshot=settings  # render a tab (cherry/graph/settings/log/about) as text
cargo run -- --version
```

On this Windows machine the default MSVC toolchain cannot link (no Visual
Studio build tools, and BusyBox `link.exe` shadows the MSVC linker), so use
the installed GNU toolchain with MinGW-w64 on `PATH`:

```powershell
cargo +stable-x86_64-pc-windows-gnu test
cargo +stable-x86_64-pc-windows-gnu run -- .
```

## Development

- Pre-commit hook (Husky): run `bun install` once after cloning; the
  `prepare` script activates hooks from `.husky/`, and committing then runs
  `cargo fmt --check` plus `cargo clippy --all-targets -- -D warnings`
  (skipped with a warning if clippy is unavailable locally).
- CI (`.github/workflows/ci.yml`) runs format check, clippy with `-D warnings`,
  and the full test suite — unit/integration tests plus PTY end-to-end tests —
  on Ubuntu, Windows, and macOS for every push and pull request, plus bounded
  cargo-fuzz runs (nightly, Ubuntu) for the branch-name validator, graph
  lanes, and text styling helpers.
- Releases (`.github/workflows/release.yml`, semantic-release): pushing
  Conventional Commits (`feat:`, `fix:`, `feat!:`) to `main` decides the next
  version, regenerates `CHANGELOG.md`, bumps `package.json`/`Cargo.toml`,
  and creates the GitHub release + tag. The build matrix then compiles and
  uploads assets for Windows (x64/x86/ARM64), macOS (x64/ARM64), Linux
  (x64/x86/ARM64/ARM), Android (arm64/arm/x64/x86), and iOS (arm64 device +
  simulators, as `libgpk_tui.a` static libraries — a standalone iOS terminal
  binary cannot exist, and current Rust/Xcode dropped 32-bit iOS targets).
  Publishing (or manually creating) the GitHub Release automatically
  triggers `.github/workflows/publish-github-package.yml`
  (`release: published`): it waits for the 13 desktop/Android archives to
  be attached to the release, downloads them from the release itself,
  stages them into the package (`bin/gpk-tui.js` launcher), syncs
  `package.json` to the tag version, and publishes the tarball to GitHub
  Packages as `@<owner>/gpk-tui` on `npm.pkg.github.com` (via
  `GITHUB_TOKEN` with `packages: write`). Those are the only two release
  destinations — the GitHub Release (tab "Releases") and GitHub Packages;
  there is intentionally no npmjs.com publishing. For
  semantic-release-created releases to trigger it, set
  `RELEASE_GITHUB_TOKEN` (PAT with Contents read/write); releases made
  with the default `GITHUB_TOKEN` do not start other workflows (GitHub
  limitation), in which case run `publish-github-package.yml` manually
  with a tag input. Prerelease tags are skipped.
  `GPK_TUI_NO_UPDATE_CHECK=1` disables the in-app update check.
- The manual-shell E2E test is Windows-only (it drives a real PowerShell);
  the AI-fix E2E verifies clipboard contents on Windows and exercises the
  flow itself everywhere else.

## Keys

| Key | Action |
|---|---|
| `q` / `Esc` | Quit |
| `Tab` / `Shift+Tab` | Next / previous tab |
| `1`–`5` | Jump to a tab |
| `Up` / `Down` | Select a setting (Settings tab) |
| `Left` / `Right` / `Enter` | Change the selected setting (saved automatically) |
| Mouse click | Click a tab title to switch; in Settings, click a row to select it and click it again to change its value; on the Cherry-pick tab, click a branch row to edit it |
| Mouse wheel | Move the Settings selection, or scroll the Log / item preview |
| `s` / `b` | Pick the source / base branch from existing local and remote-tracking branches (type to filter, arrows or click to choose; `Alt+Enter` accepts typed text verbatim, e.g. an unfetched remote branch) |
| `n` | Set the new branch name (footer prompt; `Esc` cancels) |
| `f` / `m` | Add a From-To / Merge item via commit autocomplete (type to filter suggestions, `Enter` picks one, `Alt+Enter` uses the typed hash/revspec verbatim); after adding, the next entry line opens automatically — `Esc` stops |
| `x`, `t`, `Alt+↑/↓` | Remove selected item, toggle its merge marker, reorder items |
| `Enter` | Execute the preview (Cherry-pick tab); open the update popup (About tab, when a new version is available) |
| `←`/`→`/`Tab`, `Enter`, `Esc` | In the update popup: choose Update/Cancel, confirm, cancel (`↑`/`↓` scroll the release notes) |
| `1` / `2` / `3` | In the pull-blocked dialog: skip update / pull `--rebase` / manual (suspend to a shell) |
| `1`–`6` | In the conflict dialog: theirs / ours / skip commit / abort (with confirmation) / manual fix in a shell / let AI fix it (copies a prompt; then `Enter` = done) |
| `y` / `n` | Answer the push prompt after execution |
| `Enter` (Graph tab) | Pick the two endpoints of a From-To item (press twice; order does not matter) |
| `m` (Graph tab) | Add the selected commit as a Merge item |
| Click / wheel (Graph tab) | Click a commit row to select it; wheel moves the selection |
| `Up` / `Down` | Select an item (Cherry-pick tab) |

## Configuration

Settings are stored per project in `.git/gpk-tui/config.toml`, outside the
working tree, so they are never committed by accident:

```toml
language = "en"
show_remote_branches = true
ask_before_push = true
pull_blocked = "ask"
icon_style = "unicode"  # unicode | emoji | ascii | nerd-font
```
