#!/bin/sh
# Build a universal (Apple silicon + Intel) Cue View for macOS, plus the
# headless server, and package both into a disk image:
#   target/universal-apple-darwin/release/bundle/dmg/Cue View_<version>_universal.dmg
# The image is made with hdiutil directly; Tauri's own DMG step scripts Finder,
# which fails when Finder doesn't answer.
set -eu
cd "$(dirname "$0")/.."
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null

npm run tauri build -- --target universal-apple-darwin --bundles app

for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release -p cueview-server --target "$t"
done

version=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)
bundle=target/universal-apple-darwin/release/bundle
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$bundle/macos/Cue View.app" "$stage/"
ln -s /Applications "$stage/Applications"
lipo -create -output "$stage/cueview-server" \
  target/aarch64-apple-darwin/release/cueview-server target/x86_64-apple-darwin/release/cueview-server
mkdir -p "$bundle/dmg"
dmg="$bundle/dmg/Cue View_${version}_universal.dmg"
hdiutil create -quiet -volname "Cue View" -srcfolder "$stage" -ov -format UDZO "$dmg"
echo "Built $dmg"
