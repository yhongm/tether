#!/usr/bin/env bash
set -euo pipefail

APP_NAME="Tether"
APP_VERSION="0.1.0"
BUNDLE_ID="dev.tether.terminal"
ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/${APP_NAME}.app"
STAGE_DIR="$DIST_DIR/dmg-stage"
ICONSET_DIR="$DIST_DIR/AppIcon.iconset"
ICNS_PATH="$ROOT_DIR/assets/icon.icns"
DMG_PATH="$DIST_DIR/${APP_NAME}-${APP_VERSION}-arm64.dmg"
BIN_PATH="$ROOT_DIR/target/release/tether"

mkdir -p "$DIST_DIR"

if [[ ! -x "$BIN_PATH" ]]; then
  echo "Building release binary..."
  (cd "$ROOT_DIR" && cargo build --release --bin tether)
fi

# 1. Generate high-resolution 1024px base PNG (prefer SVG if rsvg-convert available, else icon.png)
BASE_PNG="$DIST_DIR/icon-1024.png"
if command -v rsvg-convert >/dev/null 2>&1 && [[ -f "$ROOT_DIR/assets/icon.svg" ]]; then
  rsvg-convert -w 1024 -h 1024 "$ROOT_DIR/assets/icon.svg" -o "$BASE_PNG"
else
  sips -z 1024 1024 "$ROOT_DIR/assets/icon.png" --out "$BASE_PNG" >/dev/null
fi

# 2. Build .iconset -> .icns
rm -rf "$ICONSET_DIR" "$ICNS_PATH"
mkdir -p "$ICONSET_DIR"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET_DIR" -o "$ICNS_PATH"
rm -rf "$ICONSET_DIR" "$BASE_PNG"

# 3. Assemble .app bundle
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$BIN_PATH" "$APP_DIR/Contents/MacOS/tether"
chmod +x "$APP_DIR/Contents/MacOS/tether"
cp "$ICNS_PATH" "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleExecutable</key>
  <string>tether</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleVersion</key>
  <string>${APP_VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${APP_VERSION}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
EOF

# 4. Ad-hoc sign bundle
codesign --force --deep --sign - "$APP_DIR"

# 5. Build drag-to-Applications DMG
rm -rf "$STAGE_DIR" "$DMG_PATH"
mkdir -p "$STAGE_DIR"
cp -R "$APP_DIR" "$STAGE_DIR/"
ln -s /Applications "$STAGE_DIR/Applications"
hdiutil create -volname "${APP_NAME}" -srcfolder "$STAGE_DIR" -ov -format UDZO "$DMG_PATH" >/dev/null
rm -rf "$STAGE_DIR"

ls -lh "$DMG_PATH" "$ICNS_PATH"
echo "Done: $DMG_PATH"
