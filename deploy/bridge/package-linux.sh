#!/usr/bin/env bash
set -euo pipefail
arch=$1
mkdir -p dist
root=$(mktemp -d)
cid=$(docker create rmusic-bridge:public)
trap 'docker rm "$cid" >/dev/null; rm -rf "$root"' EXIT
mkdir -p "$root"/{DEBIAN,usr/bin,lib/systemd/system,usr/share/doc/rmusic-bridge}
docker cp "$cid:/usr/local/bin/rmusic-bridge" "$root/usr/bin/rmusic-bridge"
cp deploy/bridge/rmusic-bridge.service "$root/lib/systemd/system/"
cp LICENSE "$root/usr/share/doc/rmusic-bridge/copyright"
cp crates/bridge/NOTICE-HQPlayer-Control.txt "$root/usr/share/doc/rmusic-bridge/"
cat > "$root/DEBIAN/control" <<EOF
Package: rmusic-bridge
Version: $RMUSIC_VERSION
Architecture: $arch
Maintainer: R-Music <ddgsdde@users.noreply.github.com>
Depends: libc6 (>= 2.36), libasound2t64 | libasound2, ffmpeg, ca-certificates
Description: R-Music local network ALSA bridge
EOF
dpkg-deb --root-owner-group -Zxz --build "$root" "dist/rmusic-bridge-linux-$arch.deb"
tar -czf "dist/rmusic-bridge-linux-$arch.tar.gz" -C "$root" usr lib
docker save rmusic-bridge:public | gzip -1 > "dist/rmusic-bridge-docker-$arch.tar.gz"
