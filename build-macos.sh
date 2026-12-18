#!/usr/bin/env bash
# Build script for EChat on macOS (Apple Silicon arm64 & Intel x86_64)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

ARCH="$(uname -m)"
if [[ "$ARCH" == "arm64" || "$ARCH" == "aarch64" ]]; then
  ASSET_ARCH="arm64"
else
  ASSET_ARCH="x86_64"
fi

echo "Running unit tests..."
cargo test

echo "Building release echat for macOS (${ASSET_ARCH})..."
cargo build --release

DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

BIN_SRC="$ROOT_DIR/target/release/echat"
cp "$BIN_SRC" "$DIST_DIR/echat"
cp "$BIN_SRC" "$DIST_DIR/echat-macos-${ASSET_ARCH}"
chmod +x "$DIST_DIR/echat" "$DIST_DIR/echat-macos-${ASSET_ARCH}"
cp "$ROOT_DIR/echat.toml.example" "$DIST_DIR/echat.toml.example"
cp "$ROOT_DIR/supabase/schema.sql" "$DIST_DIR/schema.sql"

# Build double-clickable EChat.app launcher bundle with native .icns icon
APP_DIR="$DIST_DIR/EChat.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

VERSION="$(awk -F'"' '/^version[[:space:]]*=/{print $2; exit}' "$ROOT_DIR/Cargo.toml")"
VERSION="${VERSION:-0.10.3}"

cp "$BIN_SRC" "$APP_DIR/Contents/MacOS/echat-bin"
chmod +x "$APP_DIR/Contents/MacOS/echat-bin"

cat > "$APP_DIR/Contents/MacOS/echat-launcher" <<'LAUNCHER'
#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
BIN_PATH="$SCRIPT_DIR/echat-bin"
/usr/bin/osascript - "$BIN_PATH" <<'OSA'
on run argv
    set binPath to item 1 of argv
    set cmd to "clear && " & quoted form of binPath
    tell application "Terminal"
        activate
        do script cmd
    end tell
end run
OSA
LAUNCHER
chmod +x "$APP_DIR/Contents/MacOS/echat-launcher"

ICON_PNG="$ROOT_DIR/assets/echat-icon.png"
if [[ -f "$ICON_PNG" ]] && command -v sips >/dev/null 2>&1; then
  sips -s format icns "$ICON_PNG" --out "$APP_DIR/Contents/Resources/EChat.icns" >/dev/null
fi

cat > "$APP_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>EChat</string>
    <key>CFBundleDisplayName</key>
    <string>EChat</string>
    <key>CFBundleIdentifier</key>
    <string>com.echat.desktop</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>echat-launcher</string>
    <key>CFBundleIconFile</key>
    <string>EChat</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

echo ""
echo "Build complete!"
echo "  CLI binary : $DIST_DIR/echat"
echo "  Arch binary: $DIST_DIR/echat-macos-${ASSET_ARCH}"
echo "  App bundle : $APP_DIR"
