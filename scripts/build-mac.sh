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
#
# Notarization: with ASC_KEY_ID and ASC_ISSUER_ID set (an App Store Connect
# API key, its .p8 in ~/.appstoreconnect/private_keys/ or at ASC_KEY_PATH),
# the signed disk image is sent to Apple's notary service and the ticket is
# stapled to it, so it opens without Gatekeeper warnings. Needed for releases.
#
# Auto-update (Sparkle): the app bundles Sparkle.framework, downloaded once
# into target/sparkle/ and checked against its SHA-256. A notarized build also
# writes target/.../bundle/dmg/appcast.xml, the feed the app reads: attach it
# to the GitHub release next to the dmg (the app looks for it at
# releases/latest/download/appcast.xml, and the feed points at the dmg under
# its release name, Theater-Show-View_<version>_mac-universal.dmg). The feed
# is signed with the EdDSA key in the login keychain (account
# "theatershowview", made with Sparkle's generate_keys --account
# theatershowview). Back that key up with
#   target/sparkle/<version>/bin/generate_keys --account theatershowview -x <file>
# Without it, installed apps cannot accept any later update. Never commit it.
# Optional: NOTES=<file> with release notes (HTML) shown in the update prompt.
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

SPARKLE_VERSION=2.11.0
SPARKLE_SHA256=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
sparkle="$PWD/target/sparkle/$SPARKLE_VERSION"
if [ ! -d "$sparkle/Sparkle.framework" ]; then
  mkdir -p "$sparkle"
  curl -fsSL -o "$sparkle/Sparkle.tar.xz" \
    "https://github.com/sparkle-project/Sparkle/releases/download/$SPARKLE_VERSION/Sparkle-$SPARKLE_VERSION.tar.xz"
  echo "$SPARKLE_SHA256  $sparkle/Sparkle.tar.xz" | shasum -a 256 -c -
  tar -xf "$sparkle/Sparkle.tar.xz" -C "$sparkle"
fi

npm run tauri build -- --target universal-apple-darwin --bundles app \
  --config "{\"bundle\":{\"macOS\":{\"frameworks\":[\"$sparkle/Sparkle.framework\"]}}}"

for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release -p theatershowview-server --target "$t"
done

version=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)
bundle=target/universal-apple-darwin/release/bundle
app="$bundle/macos/Theater Show View.app"

# Sparkle's helpers carry Sparkle's own ad hoc signatures; notarization needs
# every piece signed with our Developer ID, hardened runtime and a timestamp.
# Inside out, then the app again.
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  sign() { codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$@"; }
  spk="$app/Contents/Frameworks/Sparkle.framework/Versions/B"
  sign "$spk/XPCServices/Installer.xpc"
  sign --preserve-metadata=entitlements "$spk/XPCServices/Downloader.xpc"
  sign "$spk/Autoupdate"
  sign "$spk/Updater.app"
  sign "$app/Contents/Frameworks/Sparkle.framework"
  sign --preserve-metadata=entitlements,requirements,flags "$app"
fi
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
lipo -create -output "$stage/theatershowview-server" \
  target/aarch64-apple-darwin/release/theatershowview-server target/x86_64-apple-darwin/release/theatershowview-server
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --entitlements src-tauri/Entitlements.macos.plist \
    --sign "$APPLE_SIGNING_IDENTITY" "$stage/theatershowview-server"
fi
mkdir -p "$bundle/dmg"
dmg="$bundle/dmg/Theater Show View_${version}_universal.dmg"
hdiutil create -quiet -volname "Theater Show View" -srcfolder "$stage" -ov -format UDZO "$dmg"
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$dmg"
  codesign --verify --deep --strict "$app" && echo "Signature verified."
  if [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER_ID:-}" ]; then
    key=${ASC_KEY_PATH:-$HOME/.appstoreconnect/private_keys/AuthKey_$ASC_KEY_ID.p8}
    echo "Notarizing (usually a few minutes)..."
    xcrun notarytool submit "$dmg" --key "$key" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait
    xcrun stapler staple "$dmg"
    spctl --assess --type open --context context:primary-signature -v "$dmg"

    # Sparkle feed for this release (signs the stapled dmg).
    attrs=$("$sparkle/bin/sign_update" --account theatershowview "$dmg") # sparkle:edSignature="..." length="..."
    case "$attrs" in *edSignature*) ;; *) echo "sign_update failed: $attrs" >&2; exit 1 ;; esac
    build_number=$(defaults read "$PWD/$app/Contents/Info.plist" CFBundleVersion)
    min_macos=$(defaults read "$PWD/$app/Contents/Info.plist" LSMinimumSystemVersion)
    desc=""
    if [ -n "${NOTES:-}" ]; then desc="<description><![CDATA[$(cat "$NOTES")]]></description>"; fi
    repo=https://github.com/ericdano/Theater-Show-View
    cat > "$bundle/dmg/appcast.xml" <<FEED
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Theater Show View</title>
    <item>
      <title>Theater Show View $version</title>
      <pubDate>$(LC_ALL=C date -u "+%a, %d %b %Y %H:%M:%S +0000")</pubDate>
      <sparkle:version>$build_number</sparkle:version>
      <sparkle:shortVersionString>$version</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>$min_macos</sparkle:minimumSystemVersion>
      <sparkle:fullReleaseNotesLink>$repo/releases/tag/v$version</sparkle:fullReleaseNotesLink>
      $desc
      <enclosure url="$repo/releases/download/v$version/Theater-Show-View_${version}_mac-universal.dmg" $attrs type="application/octet-stream"/>
    </item>
  </channel>
</rss>
FEED
    echo "Feed: $bundle/dmg/appcast.xml (attach it to release v$version)"
  else
    echo "Not notarized (set ASC_KEY_ID and ASC_ISSUER_ID to notarize)."
  fi
fi
echo "Built $dmg"
