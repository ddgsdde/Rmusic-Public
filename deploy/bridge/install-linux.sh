#!/bin/sh
set -eu
arch=$(dpkg --print-architecture)
case "$arch" in amd64|arm64) ;; *) echo "需要 Debian 或 Ubuntu 的 amd64 或 arm64 系统"; exit 1;; esac
cd "$(dirname "$0")"
file="rmusic-bridge-linux-$arch.deb"
if [ ! -f "$file" ]; then echo "请将对应的 $file 和本脚本放在同一目录"; exit 1; fi
apt-get install "./$file"
systemctl daemon-reload
systemctl enable --now rmusic-bridge.service
systemctl is-active rmusic-bridge.service
