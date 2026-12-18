## 安装

- **NAS** 下载 [install.sh](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/install.sh)，在独立目录执行 `sh install.sh`。也可以用本页的 `rmusic-nas.zip` 和对应处理器的 `rmusic-core-linux-*.tar.gz` 离线导入。[部署步骤与升级说明](https://github.com/ddgsdde/Rmusic-Public/blob/main/docs/NAS.md)
- **客户端** Android 选 `rmusic-android.apk`。Apple Silicon、macOS 27+ 选 `rmusic-mac-arm64.dmg`。Mac 使用临时签名，未经过 Apple 公证，播放需要 FFmpeg。
- **网桥** Mac 选 bridge DMG，Windows 选 x64 ZIP，Linux 选同架构的 DEB 与 `install-linux.sh`，或 Docker 镜像与 `bridge-compose.yaml`。embedded ZIP 提供协议和测试。[各平台安装](https://github.com/ddgsdde/Rmusic-Public/blob/main/docs/install.md)
- **音源** NAS 镜像预装 QQ 音乐和 Apple Music，另提供独立插件 ZIP。Apple Music 还需私有 Wrapper 和有效订阅。

可用本页的 `SHA256SUMS` 校验文件。升级前先备份 Core 数据与配置。
