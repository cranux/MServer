#!/bin/sh
# Builds dist/MServer-<version>-macos-<chip>.dmg. Run on a Mac: sh scripts/bundle-macos.sh [target]
set -eu
cd "$(dirname "$0")/.."
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $target in aarch64*) chip=apple-silicon ;; *) chip=intel ;; esac
# The oldest macOS the program runs on; Info.plist below says the same.
export MACOSX_DEPLOYMENT_TARGET=12.0
sh scripts/bundle-taskboard.sh
cargo build --release --target "$target"
# The disk image shows the app beside a link to Applications, to drag it there. No copy is left
# outside of it, as macOS shows an icon for each; dist had one before.
image=target/image
trap 'rm -rf "$image"' EXIT
rm -rf "$image" dist/MServer.app
app=$image/MServer.app
mkdir -p dist "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/mserver" "$app/Contents/MacOS/MServer"
cp assets/icon.icns "$app/Contents/Resources/icon.icns"
cp LICENSE.md "$app/Contents/Resources/LICENSE.md"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>MServer</string>
<key>CFBundleDisplayName</key><string>MServer</string>
<key>CFBundleIdentifier</key><string>local.mserver.app</string>
<key>CFBundleExecutable</key><string>MServer</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# Signed for this machine only; other Macs ask before opening it.
codesign --force --sign - "$app"
ln -s /Applications "$image/Applications"
dmg=dist/MServer-$version-macos-$chip.dmg
# Now and then the system is still busy with the files just written.
n=0
until hdiutil create -volname MServer -srcfolder "$image" -fs HFS+ -format UDZO -ov "$dmg"; do
  n=$((n + 1))
  [ $n -le 5 ] || exit 1
  sleep 5
done
