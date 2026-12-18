# 客户端与网桥安装

先[部署 Core](NAS.md)，然后从[同一个 Release](https://github.com/ddgsdde/Rmusic-Public/releases/latest) 选择文件，下载后用同版 `SHA256SUMS` 核对。网桥默认在局域网发现 Core，请在 Core 设备页确认接入并选择播放音区。多个 Core 并存时确认目标，避免连错服务器。

## Android

在 Android 8 或更高版本的 ARM64、x86_64 设备打开 `rmusic-android.apk`，按系统提示安装。公开版包名为 `com.rmusic.android`，与开发版分开存储，需要重新登录。以后直接安装签名相同、版本号更高的 APK。签名摘要见[证书指纹](../android/signing-fingerprint.txt)。

## Mac 客户端与菜单栏网桥

适用于 Apple Silicon 和 macOS 27 或更高版本。客户端选 `rmusic-mac-arm64.dmg`，单独做音频输出选 `rmusic-bridge-mac-arm64.dmg`。

1. 打开 DMG。已安装 FFmpeg 和 FFprobe 的用户可直接将应用拖入「应用程序」。需要安装依赖时，使用已安装的 Homebrew 运行 `brew install ffmpeg`，或双击 DMG 中的 `Install.command` 处理依赖和首次复制。
2. 打开应用，按系统提示允许局域网访问。网桥通过菜单栏操作。更新时先退出旧版本再拖入替换。
3. 公开构建采用临时签名，未经 Apple 开发者签名和公证。请先核对来源和摘要。系统可能提示开发者无法验证，无需关闭系统安全保护。

## Windows 网桥

解压 `rmusic-bridge-windows-x64.zip`，双击 `install-windows.cmd`。脚本检查 FFmpeg 和 FFprobe，缺失时调用 winget，安装后按提示重新运行脚本。程序和开始菜单快捷方式只安装到当前账号。运行期间保留网桥进程。也可下载单独的 `rmusic-bridge.exe` 在终端使用。

默认使用 WASAPI，公开安装包不含 ASIO SDK。

## Linux 网桥

Debian 12 或 Ubuntu 24.04 及更高版本，使用 systemd 时下载 `install-linux.sh` 和对应的 `rmusic-bridge-linux-amd64.deb` 或 `rmusic-bridge-linux-arm64.deb` 到同一目录。

```sh
sudo sh install-linux.sh
systemctl status rmusic-bridge
```

安装器调用 apt 安装依赖并启动服务。升级后使用 `sudo systemctl restart rmusic-bridge`。需要手动安装时，另有相同架构的 `rmusic-bridge-linux-*.tar.gz`。运行 `rmusic-bridge --devices` 列出 ALSA 设备，`rmusic-bridge --discover` 查看发现结果。不要在未知硬件上开启 DSD 直通。

### Docker 网桥

宿主机须有可用的 `/dev/snd`。下载 `bridge-compose.yaml` 和匹配架构的 `rmusic-bridge-docker-*.tar.gz`，与 Core 项目分目录存放。以 AMD64 为例，ARM64 机器将文件名中的 amd64 改为 arm64。

```sh
docker load -i rmusic-bridge-docker-amd64.tar.gz
AUDIO_GID="$(stat -c %g /dev/snd/controlC0)" docker compose -f bridge-compose.yaml up -d
```

若声卡编号不同，改用对应的 controlC 设备。保留 bridge-data 卷可保持设备身份。

## AirPlay、HQPlayer 和嵌入式设备

Windows 和 Linux 网桥附带适配器入口。AirPlay 需另下 `rmusic-airplay.zip`，在 Python 3.12+ 虚拟环境安装其中的 requirements.txt。将 `RMUSIC_PYTHON` 指向该解释器，在解压目录执行 `rmusic-bridge --airplay-adapter adapter.py --airplay-discover`。参见 [AirPlay 配置](plugins/airplay.md)。HQPlayer 使用已有的本地服务，执行 `rmusic-bridge --hqplayer 主机地址 --hqplayer-status` 可读取状态。两种输出模式接入 Core 时均需指定局域网 `--core` 和保存受限凭证的 `--token-file`。

`rmusic-embedded-bridge.zip` 包含[协议](embedded-bridge.md)、[P4 开发说明](p4-development.md)和测试用例。本仓库未包含具体板卡的可刷写固件。
