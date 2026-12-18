#!/bin/bash
set -eu
cd "$(dirname "$0")"
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v ffmpeg >/dev/null || ! command -v ffprobe >/dev/null; then
    if ! command -v brew >/dev/null; then
        echo '请先从 https://brew.sh 安装 Homebrew，再打开此安装器。'
        open https://brew.sh
        exit 1
    fi
    brew install ffmpeg
fi
for app in ./*.app; do
    name=$(basename "$app")
    if [[ -e "/Applications/$name" ]]; then
        echo "已存在 $name。请退出应用后，在访达中拖入应用程序文件夹并确认替换。"
        exit 0
    fi
    ditto "$app" "/Applications/$name"
    open "/Applications/$name"
done
