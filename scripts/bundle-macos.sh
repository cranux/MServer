#!/bin/sh
# Builds dist/MServer.app and dist/MServer-<version>-macos-<chip>.zip.
# Run on a Mac: sh scripts/bundle-macos.sh [target]
set -eu
cd "$(dirname "$0")/.."
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $target in aarch64*) chip=apple-silicon ;; *) chip=intel ;; esac
cargo build --release --target "$target"
app=dist/MServer.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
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
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# Signed for this machine only; other Macs ask before opening it.
codesign --force --sign - "$app"
(cd dist && ditto -c -k --keepParent MServer.app "MServer-$version-macos-$chip.zip")
