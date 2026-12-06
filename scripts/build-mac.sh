#!/bin/sh
# Build a universal (Apple silicon + Intel) Theater Show View for macOS, plus the
# headless server, and package both into a disk image:
#   target/universal-apple-darwin/release/bundle/dmg/Theater Show View_<version>_universal.dmg
# The image is made with hdiutil directly; Tauri's own DMG step scripts Finder,
# which fails when Finder doesn't answer.
#
# Signing: uses APPLE_SIGNING_IDENTITY if set, otherwise the first
# "Developer ID Application" certificate in the keychain. Set
# APPLE_SIGNING_IDENTITY=- to build unsigned (ad hoc).
set -eu
cd "$(dirname "$0")/.."
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null

if [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then
  APPLE_SIGNING_IDENTITY=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)
fi
if [ -z "$APPLE_SIGNING_IDENTITY" ] || [ "$APPLE_SIGNING_IDENTITY" = "-" ]; then
  echo "No Developer ID certificate: building unsigned (ad hoc)."
  unset APPLE_SIGNING_IDENTITY
else
  echo "Signing as: $APPLE_SIGNING_IDENTITY"
  export APPLE_SIGNING_IDENTITY # Tauri signs the app with hardened runtime
fi

npm run tauri build -- --target universal-apple-darwin --bundles app

for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release -p cueview-server --target "$t"
done

version=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)
bundle=target/universal-apple-darwin/release/bundle
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$bundle/macos/Theater Show View.app" "$stage/"
ln -s /Applications "$stage/Applications"
lipo -create -output "$stage/cueview-server" \
  target/aarch64-apple-darwin/release/cueview-server target/x86_64-apple-darwin/release/cueview-server
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$stage/cueview-server"
fi
mkdir -p "$bundle/dmg"
dmg="$bundle/dmg/Theater Show View_${version}_universal.dmg"
hdiutil create -quiet -volname "Theater Show View" -srcfolder "$stage" -ov -format UDZO "$dmg"
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$dmg"
  codesign --verify --deep --strict "$bundle/macos/Theater Show View.app" && echo "Signature verified."
fi
echo "Built $dmg"
