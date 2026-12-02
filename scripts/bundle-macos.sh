#!/bin/sh
# Build galata-desk as a macOS app bundle: target/bundle/Galata Desk.app
#
#   ./scripts/bundle-macos.sh                       this Mac's architecture
#   ./scripts/bundle-macos.sh --universal           Apple silicon and Intel
#   ./scripts/bundle-macos.sh --universal --package and the release files:
#       target/bundle/galata-desk-<version>-macos.zip
#       target/bundle/galata-desk-<version>-macos.dmg
#       target/bundle/SHA256SUMS
#
# The bundle carries the app icon (assets/AppIcon.icns), so Finder, the Dock
# and Launchpad show the Galata Tower. It is signed with GALATA_SIGN_IDENTITY
# when that names a Developer ID in the keychain, and ad hoc otherwise. An ad
# hoc app downloaded by a browser is held by Gatekeeper on first launch; one
# installed by scripts/install.sh is not, since curl marks nothing as
# downloaded.
set -eu

cd "$(dirname "$0")/.."

universal=0
package=0
for arg in "$@"; do
  case "$arg" in
    --universal) universal=1 ;;
    --package) package=1 ;;
    *) echo "usage: $0 [--universal] [--package]" >&2; exit 2 ;;
  esac
done

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="target/bundle"
app="$out/Galata Desk.app"

if [ "$universal" = 1 ]; then
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    rustup target add "$target" >/dev/null
    cargo build --release --locked -p galata-desk --target "$target"
  done
  binary="target/universal/galata-desk"
  mkdir -p target/universal
  lipo -create -output "$binary" \
    target/aarch64-apple-darwin/release/galata-desk \
    target/x86_64-apple-darwin/release/galata-desk
else
  cargo build --release --locked -p galata-desk
  binary="target/release/galata-desk"
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/galata-desk"
cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Galata Desk</string>
  <key>CFBundleDisplayName</key><string>Galata Desk</string>
  <key>CFBundleIdentifier</key><string>dev.galata.desk</string>
  <key>CFBundleExecutable</key><string>galata-desk</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.finance</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

identity="${GALATA_SIGN_IDENTITY:--}"
if [ "$identity" = "-" ]; then
  codesign --force --sign - "$app" >/dev/null 2>&1 ||
    echo "note: the bundle could not be signed; it may need approving on first launch" >&2
else
  # Hardened runtime and a secure timestamp: what notarisation asks for.
  codesign --force --options runtime --timestamp --sign "$identity" "$app"
fi

if [ "$package" = 1 ]; then
  zip="$out/galata-desk-$version-macos.zip"
  dmg="$out/galata-desk-$version-macos.dmg"
  rm -f "$zip" "$dmg" "$out/SHA256SUMS"
  # ditto keeps the bundle's signature and attributes; zip would not.
  ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
  # The disk image: the app beside a link to Applications, to drag across.
  stage="$out/dmg"
  rm -rf "$stage"
  mkdir -p "$stage"
  cp -R "$app" "$stage/"
  ln -s /Applications "$stage/Applications"
  hdiutil create -quiet -volname "Galata Desk $version" -srcfolder "$stage" \
    -fs HFS+ -format UDZO -ov "$dmg"
  rm -rf "$stage"
  if [ "$identity" != "-" ]; then
    codesign --force --timestamp --sign "$identity" "$dmg"
  fi
  (cd "$out" && shasum -a 256 "$(basename "$zip")" "$(basename "$dmg")" > SHA256SUMS)
  echo "$zip"
  echo "$dmg"
fi

echo "$app"
