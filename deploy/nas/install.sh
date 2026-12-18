#!/bin/sh
# R-Music NAS. Run from the directory where the Compose project should live.
set -eu
umask 077
release='latest'
base="https://github.com/ddgsdde/Rmusic-Public/releases"
if [ "$release" = latest ]; then url="$base/latest/download"; else url="$base/download/$release"; fi
for tool in docker curl sha256sum awk; do
    command -v "$tool" >/dev/null || { echo "需要 $tool" >&2; exit 1; }
done
docker compose version >/dev/null
case "$(docker info -f '{{.Architecture}}')" in
    amd64|x86_64) arch=amd64 ;;
    arm64|aarch64) arch=arm64 ;;
    *) echo "仅支持 Linux AMD64 和 ARM64 NAS" >&2; exit 1 ;;
esac
if [ -f compose.yaml ] && ! grep -qx 'name: rmusic-public' compose.yaml; then
    echo "当前目录已有其他 Compose 项目，请在独立目录运行。" >&2
    exit 1
fi
tmp=$(mktemp -d .rmusic-install.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
fetch() { curl -fsSL --retry 3 -o "$tmp/$1" "$url/$1"; }
fetch SHA256SUMS
asset="rmusic-core-linux-$arch.tar.gz"
for file in compose.yaml "$asset"; do
    fetch "$file"
    (cd "$tmp" && awk -v f="$file" '$2==f{print}' SHA256SUMS | sha256sum -c -)
done
if [ ! -e .env ]; then
    printf 'RMUSIC_MUSIC=./music\nRMUSIC_PORT=7800\n' > .env
fi
mkdir -p music
if [ ! -e compose.yaml ]; then cp "$tmp/compose.yaml" compose.yaml; fi
docker compose config -q
docker load -i "$tmp/$asset"
docker compose up -d
echo "请打开 http://NAS地址:端口（默认 7800），曲库目录填写 /music。"
for attempt in $(seq 1 40); do
    if docker compose exec -T core python3 -c 'import os,urllib.request;urllib.request.urlopen("http://127.0.0.1:"+os.environ["RMUSIC_PORT"]+"/api/v1/status",timeout=2)' 2>/dev/null; then
        echo "Core 已启动。若为首次使用，请在私人终端运行以下命令读取初始化令牌。"
        echo "docker compose exec core cat /data/bootstrap.token"
        exit 0
    fi
    sleep 2
done
echo "Core 尚未就绪。请运行 docker compose logs --tail 60 core" >&2
exit 1
