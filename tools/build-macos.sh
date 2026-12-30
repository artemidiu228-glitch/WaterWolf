#!/bin/bash
# Build Waterwolf.app (universal or single-arch) for macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
VERSION="${WATERWOLF_VERSION:-0.10.1}"
DIST="dist"
APP="$DIST/Waterwolf.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp packaging/macos/Info.plist "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP/Contents/Info.plist" 2>/dev/null || true
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist" 2>/dev/null || true

if [ "${WATERWOLF_UNIVERSAL:-0}" = "1" ]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null 2>&1 || true
  HOST_ARCH="$(uname -m)"
  if [ "$HOST_ARCH" = "arm64" ]; then
    CROSS_TARGET="x86_64-apple-darwin"
  else
    CROSS_TARGET="aarch64-apple-darwin"
  fi
  cargo build --release -p waterwolf-app
  cargo build --release -p waterwolf-app --target "$CROSS_TARGET"
  lipo -create \
    "target/release/waterwolf" \
    "target/$CROSS_TARGET/release/waterwolf" \
    -output "$APP/Contents/MacOS/waterwolf"
  ARCH="universal"
else
  ARCH="$(uname -m)"
  cargo build --release -p waterwolf-app
  cp "target/release/waterwolf" "$APP/Contents/MacOS/waterwolf"
  if [ "$ARCH" = "arm64" ]; then ARCH="arm64"; else ARCH="x64"; fi
fi

# Optional app icon: assemble iconset from the repository PNG sizes.
ICONSET="$DIST/waterwolf.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
if [ -f logo/png/waterwolf-256.png ]; then
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" logo/png/waterwolf-256.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null 2>&1 || true
    double=$((size * 2))
    if [ "$double" -le 1024 ]; then
      sips -z "$double" "$double" logo/png/waterwolf-256.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null 2>&1 || true
    fi
  done
  iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/waterwolf.icns" >/dev/null 2>&1 || true
fi

codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true
ZIP="$DIST/Waterwolf-${VERSION}-macos-${ARCH}.zip"
rm -f "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
echo "Built $ZIP"
