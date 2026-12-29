#!/usr/bin/env bash
# Unix releases use the engines built at this commit, even when the upstream
# engine index has advanced to a different protocol revision.
set -euo pipefail
cd "$(dirname "$0")/.."
os=${1:?macos or linux}
arch=${2:?x64 or arm64}
case "$os-$arch-$(uname -s)-$(uname -m)" in
  linux-x64-Linux-x86_64|linux-arm64-Linux-aarch64|macos-arm64-Darwin-arm64|macos-x64-Darwin-x86_64) ;;
  macos-arm64-Darwin-x86_64) export KODA_TARGET=aarch64-apple-darwin ;;
  *) echo 'Unsupported host and target combination.' >&2; exit 1 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export KODA_ENGINE_DIR="$work/engines"
mkdir -p "$KODA_ENGINE_DIR" dist
if [[ $os == linux ]]; then
  suffix=tar.zst
  bash apps/browser-engine/scripts/package-linux.sh --arch "$arch" "$work/browser"
  bash apps/office-engine/scripts/package-linux.sh --arch "$arch" "$work/office"
  mv "$work/browser"/*.tar.zst "$KODA_ENGINE_DIR/koda-browser.tar.zst"
  mv "$work/office"/*.tar.zst "$KODA_ENGINE_DIR/koda-office.tar.zst"
else
  suffix=zip
  bash apps/browser-engine/scripts/package-release.sh --arch "$arch" --assemble-only "$work/browser.zip"
  ditto -x -k "$work/browser.zip" "$work/browser"
  browser="$work/browser/OpenCode Browser Engine.app"
  codesign --force --deep --sign - "$browser"
  codesign --verify --deep --strict "$browser"
  ditto -c -k --keepParent "$browser" "$KODA_ENGINE_DIR/koda-browser.zip"
  bash apps/office-engine/scripts/package-macos.sh --arch "$arch" "$work/office"
  mv "$work/office"/*.zip "$KODA_ENGINE_DIR/koda-office.zip"
fi

pin() {
  local kind=$1 version=$2 archive="$KODA_ENGINE_DIR/koda-$1.$suffix"
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] && [[ -s $archive ]] || return 1
  printf 'koda-%s-v1:%s-%s:%s:%s:%s' "$kind" "$os" "$arch" "$version" \
    "$(wc -c < "$archive" | tr -d ' ')" "$(shasum -a 256 "$archive" | awk '{print $1}')"
}
cef=$(grep -A1 '^name = "cef-dll-sys"$' apps/browser-engine/Cargo.lock | sed -n 's/^version = ".*+\(.*\)"$/\1/p')
browser_rev=$(awk '/^pub const ENGINE_REVISION:/{sub(/;/, "", $NF); print $NF}' crates/browser-pane/src/installer.rs)
bo=$(grep -A1 '^name = "betteroffice-opc"$' apps/office-engine/Cargo.lock | cut -d '"' -f2 | tail -1)
office_rev=$(awk '/^pub const OFFICE_ENGINE_REVISION:/{sub(/;/, "", $NF); print $NF}' features/office/src/engine/installer.rs)
KODA_BROWSER_BUNDLE=$(pin browser "$cef.$browser_rev")
KODA_OFFICE_BUNDLE=$(pin office "$bo.$office_rev")
export KODA_BROWSER_BUNDLE KODA_OFFICE_BUNDLE
if [[ $os == linux ]]; then
  cargo build --release --locked -p opencode-desktop
  bash apps/desktop/scripts/package-linux.sh target/release/opencode-desktop dist
else
  export KODA_PGO_USE=0
  bash apps/desktop/scripts/build-app.sh "$work/app"
  app="$work/app/Koda.app"
  codesign --verify --deep --strict "$app"
  if [[ $arch == arm64 && $(uname -m) == x86_64 ]]; then
    # The Intel host cannot run arm64 executables. Inspect the shipped binaries instead.
    resources="$app/Contents/Resources"
    ditto -x -k "$resources/koda-office.zip" "$work/check-office"
    codesign --verify --deep --strict "$work/check-office/OpenCode Office Engine.app"
    lipo "$app/Contents/MacOS/opencode-desktop" -verify_arch arm64
    lipo "$resources/koda-cli" -verify_arch arm64
    lipo "$work/check-office/OpenCode Office Engine.app/Contents/MacOS/opencode-office-engine" -verify_arch arm64
    lipo "$browser/Contents/MacOS/opencode-browser-engine" -verify_arch arm64
    lipo "$browser/Contents/Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework" -verify_arch arm64
    for helper in "$browser"/Contents/Frameworks/*.app/Contents/MacOS/*; do
      lipo "$helper" -verify_arch arm64
    done
    cmp "$resources/koda-browser.zip" "$KODA_ENGINE_DIR/koda-browser.zip"
    cmp "$resources/koda-office.zip" "$KODA_ENGINE_DIR/koda-office.zip"
  else
    "$app/Contents/MacOS/opencode-desktop" --office-check
  fi
  stem="dist/Koda-$KODA_VERSION-macos-$arch"
  ditto -c -k --keepParent "$app" "$stem.zip"
  mkdir "$work/image"
  mv "$app" "$work/image/"
  ln -s /Applications "$work/image/Applications"
  hdiutil create -srcfolder "$work/image" -volname Koda -format UDZO "$stem.dmg"
  hdiutil verify "$stem.dmg"
fi
