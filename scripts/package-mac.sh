#!/bin/bash
set -euo pipefail
product=$1
case "$product" in
    RMusicDesktop) target=rmusic-mac ;;
    RMusicBridge) target=rmusic-bridge-mac ;;
    *) exit 2 ;;
esac
export RMUSIC_MAC_DIST_DIR="$RUNNER_TEMP/$product"
macos/script/build_and_run.sh --build-only "$product"
app="$RMUSIC_MAC_DIST_DIR/$product.app"
codesign --verify --deep --strict "$app"
cp deploy/bridge/install-mac.command "$RMUSIC_MAC_DIST_DIR/Install.command"
chmod +x "$RMUSIC_MAC_DIST_DIR/Install.command"
cp LICENSE "$RMUSIC_MAC_DIST_DIR/LICENSE.txt"
ln -s /Applications "$RMUSIC_MAC_DIST_DIR/Applications"
mkdir -p dist
hdiutil create -volname "$product" -srcfolder "$RMUSIC_MAC_DIST_DIR" -format UDZO "dist/$target-arm64.dmg"
hdiutil verify "dist/$target-arm64.dmg"
