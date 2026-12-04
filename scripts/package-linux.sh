#!/usr/bin/env bash
set -euo pipefail

TARGET="${1:-x86_64-unknown-linux-gnu}"
OUT_DIR="${2:-dist}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"

BIN_PATH="${TARGET_DIR}/${TARGET}/release/openscraper"
if [[ ! -f "${BIN_PATH}" ]]; then
  BIN_PATH="${TARGET_DIR}/release/openscraper"
fi
if [[ ! -f "${BIN_PATH}" ]]; then
  echo "Release binary not found at ${BIN_PATH}" >&2
  exit 1
fi

mkdir -p "${OUT_DIR}"
STAGE="${OUT_DIR}/OpenScraper-linux-x86_64"
rm -rf "${STAGE}"
mkdir -p "${STAGE}"

cp "${BIN_PATH}" "${STAGE}/openscraper"
chmod +x "${STAGE}/openscraper"
cp "README.md" "${STAGE}/README.md"
cp "LICENSE" "${STAGE}/LICENSE"
printf "Built with Slint (https://slint.dev) — Licensed under Slint Royalty-Free Desktop License v2.0 / GNU GPLv3.\n" > "${STAGE}/SLINT-ATTRIBUTION.txt"

TAR_PATH="${OUT_DIR}/OpenScraper-linux-x86_64.tar.gz"
tar -czf "${TAR_PATH}" -C "${OUT_DIR}" "OpenScraper-linux-x86_64"
test -f "${TAR_PATH}"
echo "Created ${TAR_PATH}"

if command -v dpkg-deb >/dev/null 2>&1; then
  VERSION="$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml || true)"
  VERSION="${VERSION:-0.1.0}"
  DEB_ROOT="${OUT_DIR}/deb-pkg"
  rm -rf "${DEB_ROOT}"
  mkdir -p "${DEB_ROOT}/DEBIAN" \
           "${DEB_ROOT}/usr/bin" \
           "${DEB_ROOT}/usr/share/applications" \
           "${DEB_ROOT}/usr/share/doc/openscraper"

  cp "${BIN_PATH}" "${DEB_ROOT}/usr/bin/openscraper"
  chmod 0755 "${DEB_ROOT}/usr/bin/openscraper"
  cp "LICENSE" "${DEB_ROOT}/usr/share/doc/openscraper/LICENSE"
  cp "${STAGE}/SLINT-ATTRIBUTION.txt" "${DEB_ROOT}/usr/share/doc/openscraper/SLINT-ATTRIBUTION.txt"

  cat > "${DEB_ROOT}/usr/share/applications/openscraper.desktop" <<'EOF'
[Desktop Entry]
Name=OpenScraper
Comment=Native desktop web-to-Markdown scraper with interactive WebView preview
Exec=openscraper
Terminal=false
Type=Application
Categories=Utility;Network;
EOF

  cat > "${DEB_ROOT}/DEBIAN/control" <<EOF
Package: openscraper
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Depends: libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libgl1, libgtk-3-0, libwebkit2gtk-4.1-0
Maintainer: Subham Maity <https://github.com/Subham-Maity>
Description: Native desktop web-to-Markdown scraper with interactive WebView preview
 Built with Slint (https://slint.dev).
EOF

  DEB_PATH="${OUT_DIR}/OpenScraper-linux-x86_64.deb"
  dpkg-deb --build "${DEB_ROOT}" "${DEB_PATH}"
  test -f "${DEB_PATH}"
  echo "Created ${DEB_PATH}"
fi
