#!/usr/bin/env bash
# Builds the Linux Arch package inside an archlinux:base-devel container (run as root, repo checked out at $PWD).
# Same script runs in CI and on a local build box. Output: dist/stereo-linux-<pkgver>-<pkgrel>-x86_64.pkg.tar.zst + .sha256
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CARGO_HOME_DIR="${CARGO_HOME_DIR:-$ROOT/.cargo-home}"

# Install everything makepkg would pull with -s, as root, so makepkg itself never needs sudo.
# -Syu (not -Sy): a partial upgrade on a pinned, aging image can break libraries.
# Mirrors stall now and then ("Operation too slow"), so retry.
for attempt in 1 2 3; do
  pacman -Syu --noconfirm --needed git nodejs \
    rust cargo pkgconf gtk4 libadwaita gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav libsecret && break
  [ "$attempt" -lt 3 ] || { echo "pacman failed 3 times"; exit 1; }
  echo "pacman attempt $attempt failed, retrying"; sleep 10
done

id build >/dev/null 2>&1 || useradd -m build
mkdir -p "$CARGO_HOME_DIR" "$ROOT/dist"
chown -R build:build "$ROOT/linux" "$ROOT/dist" "$CARGO_HOME_DIR"

# Tests already run in CI on main; check() would compile every test binary again (minutes + RAM).
sudo_build() { runuser -u build -- env CARGO_HOME="$CARGO_HOME_DIR" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" "$@"; }
# Guard: a release bump that forgot to commit Cargo.lock (stereo's own version entry) would fail every --locked step.
# `update --workspace` rewrites only the workspace member's entry; all dependency versions stay as locked.
if ! (cd "$ROOT/linux" && sudo_build cargo metadata --locked --format-version 1 >/dev/null 2>&1); then
  echo "WARNING: linux/Cargo.lock is out of date for Cargo.toml; syncing the workspace entry (commit it!)"
  (cd "$ROOT/linux" && sudo_build cargo update --workspace)
fi
cd "$ROOT/linux/packaging"
sudo_build makepkg -f --noconfirm --nocheck

PKG=$(ls -1 stereo-linux-*-x86_64.pkg.tar.zst | head -1)
[ -n "$PKG" ] || { echo "no package produced"; exit 1; }
cp "$PKG" "$ROOT/dist/"
(cd "$ROOT/dist" && sha256sum "$PKG" > "$PKG.sha256" && ls -l)
pacman -Qip "$ROOT/dist/$PKG"
echo "pkg=$PKG" > "$ROOT/dist/.pkg"
