#!/usr/bin/env bash
# Install the gpk-tui binary straight from GitHub Releases.
# No npm, no Node.js, no Rust toolchain required.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/yuuki-kagura/gpk-tui/main/install.sh | bash
#   curl -fsSL .../install.sh | bash -s -- --version v0.1.21
#   ./install.sh --dir "$HOME/.local/bin"
#
# Environment overrides:
#   GPK_TUI_REPO        owner/repo to download from (default yuuki-kagura/gpk-tui)
#   GPK_TUI_VERSION     release tag, e.g. v0.1.21 (default: latest)
#   GPK_TUI_INSTALL_DIR destination directory
#
# Supported platforms (raw binary assets of each GitHub Release):
#   Linux x64/x86/ARM64/ARM, macOS x64/ARM64, Android (Termux/adb shell)
#   arm64/ARM/x64/x86, and Windows x64/x86/ARM64 (via Git Bash/MSYS/Cygwin).
#   iOS ships static libraries only (no standalone terminal binary).
set -euo pipefail

REPO="${GPK_TUI_REPO:-yuuki-kagura/gpk-tui}"
VERSION="${GPK_TUI_VERSION:-latest}"
INSTALL_DIR="${GPK_TUI_INSTALL_DIR:-}"

usage() {
    cat <<'EOF'
Install the gpk-tui binary from GitHub Releases (no npm/Node/Rust needed).

Usage:
  install.sh [--version <tag>] [--dir <path>] [--repo <owner/repo>]

Options:
  --version <tag>   Release tag to install, e.g. v0.1.21 (default: latest)
  --dir <path>      Install directory (default: ~/.local/bin, or $PREFIX/bin
                    on Termux)
  --repo <spec>     owner/repo to download from (default: yuuki-kagura/gpk-tui)
  -h, --help        Show this help

Environment: GPK_TUI_VERSION, GPK_TUI_INSTALL_DIR, GPK_TUI_REPO.

Example:
  curl -fsSL https://raw.githubusercontent.com/yuuki-kagura/gpk-tui/main/install.sh | bash
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION="${2:?--version needs a tag}"; shift 2 ;;
        --dir) INSTALL_DIR="${2:?--dir needs a path}"; shift 2 ;;
        --repo) REPO="${2:?--repo needs owner/repo}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "install.sh: unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done

die() { echo "install.sh: $*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v uname >/dev/null 2>&1 || die "uname is required"

os="$(uname -s)"
machine="$(uname -m)"

case "$machine" in
    x86_64|amd64) cpu=x64 ;;
    i386|i486|i586|i686) cpu=x86 ;;
    aarch64|arm64) cpu=arm64 ;;
    armv7l|armv7|armv6l|arm) cpu=arm ;;
    *) die "unsupported CPU architecture: $machine" ;;
esac

exe_suffix=""
is_windows=0
is_android=0
case "$os" in
    Linux)
        if [ -n "${ANDROID_ROOT:-}" ] || [ -n "${TERMUX_VERSION:-}" ] || [ "$(uname -o 2>/dev/null || true)" = "Android" ]; then
            is_android=1
        fi
        ;;
    Darwin) ;;
    # Git Bash reports MINGW*/MSYS*, some Windows bash builds report
    # Windows_NT directly.
    MINGW*|MSYS*|CYGWIN*|Windows_NT*) is_windows=1; exe_suffix=".exe" ;;
    *) die "unsupported OS: $os" ;;
esac

if [ "$is_android" = 1 ]; then
    platform="android-$cpu"
elif [ "$os" = "Darwin" ]; then
    platform="macos-$cpu"
elif [ "$is_windows" = 1 ]; then
    platform="windows-$cpu"
else
    platform="linux-$cpu"
fi

if [ -z "$INSTALL_DIR" ]; then
    if [ "$is_android" = 1 ] && [ -n "${PREFIX:-}" ]; then
        INSTALL_DIR="$PREFIX/bin"
    else
        INSTALL_DIR="$HOME/.local/bin"
    fi
fi

if [ "$VERSION" = "latest" ]; then
    api="https://api.github.com/repos/$REPO/releases/latest"
    TAG="$(curl -fsSL "$api" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)"
    [ -n "$TAG" ] || die "could not resolve the latest release from $api"
else
    TAG="$VERSION"
    case "$TAG" in v*) ;; *) TAG="v$TAG" ;; esac
fi

asset="gpk-tui-$TAG-$platform$exe_suffix"
url="https://github.com/$REPO/releases/download/$TAG/$asset"
target="$INSTALL_DIR/gpk-tui$exe_suffix"

echo "Installing gpk-tui $TAG ($platform) -> $target"
mkdir -p "$INSTALL_DIR"
# Temp file next to the target: no mktemp variations across busybox/coreutils
# and the final rename stays on one filesystem.
tmp="$INSTALL_DIR/.gpk-tui.download.$$"
trap 'rm -f "$tmp"' EXIT
curl -fL --retry 3 --retry-delay 1 -o "$tmp" "$url" \
    || die "download failed: $url"
if command -v install >/dev/null 2>&1; then
    install -m 0755 "$tmp" "$target"
else
    mv -f "$tmp" "$target"
    chmod 0755 "$target"
fi
trap - EXIT
rm -f "$tmp"

"$target" --version

case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *)
        echo
        echo "NOTE: $INSTALL_DIR is not on your PATH. Add it, e.g.:"
        echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
        ;;
esac
