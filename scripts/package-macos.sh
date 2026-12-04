#!/usr/bin/env bash
set -euo pipefail

TARGET="${1:-aarch64-apple-darwin}"
ARCH_LABEL="${2:-arm64}"
OUT_DIR="${3:-dist}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"

BIN_PATH="${TARGET_DIR}/${TARGET}/release/openscraper"
if [[ ! -f "${BIN_PATH}" ]]; then
  BIN_PATH="${TARGET_DIR}/release/openscraper"
fi
if [[ ! -f "${BIN_PATH}" ]]; then
  echo "Release binary not found at ${BIN_PATH}" >&2
  exit 1
fi

VERSION="$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml || true)"
VERSION="${VERSION:-0.1.0}"

mkdir -p "${OUT_DIR}"
APP_DIR="${OUT_DIR}/OpenScraper.app"
rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${BIN_PATH}" "${APP_DIR}/Contents/MacOS/openscraper"
chmod +x "${APP_DIR}/Contents/MacOS/openscraper"
cp "README.md" "${APP_DIR}/Contents/Resources/README.md"
cp "LICENSE" "${APP_DIR}/Contents/Resources/LICENSE"
printf "Built with Slint (https://slint.dev) — Licensed under Slint Royalty-Free Desktop License v2.0 / GNU GPLv3.\n" > "${APP_DIR}/Contents/Resources/SLINT-ATTRIBUTION.txt"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>OpenScraper</string>
  <key>CFBundleDisplayName</key>
  <string>OpenScraper</string>
  <key>CFBundleIdentifier</key>
  <string>com.subhammaity.openscraper</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleExecutable</key>
  <string>openscraper</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

APP_TAR="${OUT_DIR}/OpenScraper-macos-${ARCH_LABEL}.app.tar.gz"
tar -czf "${APP_TAR}" -C "${OUT_DIR}" "OpenScraper.app"
test -f "${APP_TAR}"
echo "Created ${APP_TAR}"

DMG_STAGE="${OUT_DIR}/dmg-stage"
rm -rf "${DMG_STAGE}"
mkdir -p "${DMG_STAGE}"
cp -R "${APP_DIR}" "${DMG_STAGE}/"
ln -s /Applications "${DMG_STAGE}/Applications"
cp "README.md" "${DMG_STAGE}/README.md"
cp "LICENSE" "${DMG_STAGE}/LICENSE"
cp "${APP_DIR}/Contents/Resources/SLINT-ATTRIBUTION.txt" "${DMG_STAGE}/SLINT-ATTRIBUTION.txt"

DMG_PATH="${OUT_DIR}/OpenScraper-macos-${ARCH_LABEL}.dmg"
rm -f "${DMG_PATH}"
hdiutil create -volname "OpenScraper" -srcfolder "${DMG_STAGE}" -ov -format UDZO "${DMG_PATH}"
test -f "${DMG_PATH}"
echo "Created ${DMG_PATH}"
