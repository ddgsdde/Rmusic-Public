# R-Music

自托管音乐播放器。把 Core 放到 NAS，用浏览器、Mac 或 Android 管理曲库、收听在线音源，再将播放交给本机或局域网里的网桥。

[下载最新版](https://github.com/ddgsdde/Rmusic-Public/releases/latest) · [安装到 NAS](docs/NAS.md) · [客户端与网桥](docs/install.md) · [构建记录](https://github.com/ddgsdde/Rmusic-Public/actions/workflows/release.yml)

## 先在 NAS 上启动 Core

适用于有 Docker Compose v2 的 Linux NAS，支持 AMD64 和 ARM64。在 NAS 终端里用有 Docker 权限的账号执行以下命令。

```sh
mkdir -p rmusic && cd rmusic
curl -fL https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/install.sh -o install.sh
sh install.sh
```

打开 `http://NAS局域网地址:7800`。按照终端提示创建管理员，在曲库中添加 `/music`。默认映射当前目录的 `music` 子目录。已有音乐文件夹、图形界面导入、插件登录和更新步骤见 [NAS 指南](docs/NAS.md)。

## 选择播放设备

| 设备 | 下载 | 说明 |
| --- | --- | --- |
| 浏览器 | 随 Core 提供 | 打开 NAS 地址即可 |
| Android 8+ | [APK](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-android.apk) | ARM64、x86_64 |
| Mac | [客户端](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-mac-arm64.dmg) · [菜单栏网桥](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-bridge-mac-arm64.dmg) | Apple Silicon、macOS 27+，临时签名，未公证 |
| Windows | [网桥安装包](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-bridge-windows-x64.zip) | x64、WASAPI |
| Linux | [AMD64](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-bridge-linux-amd64.deb) · [ARM64](https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/rmusic-bridge-linux-arm64.deb) | ALSA，另有 Docker 和归档包 |
| 嵌入式设备 | [接入协议与测试](docs/embedded-bridge.md) | P4、S3 等设备需要各自的固件 |

## 音源与扩展

镜像预装 [QQ 音乐](docs/plugins/qqmusic.md)、[Apple Music](docs/plugins/applemusic.md)、[网易云元数据](docs/plugins/netease-metadata.md) 和 [OpenSubsonic](docs/plugins/opensubsonic.md)。请使用自己的账号和相应的服务权限。Apple Music 需要单独部署私有 Wrapper。各插件和 Home Assistant 集成均可从 Release 单独下载。

[外出访问](docs/remote-access.md) · [开发插件](docs/plugin-development.md) · [接口规范](docs/core-plugin-api-v1.md) · [Home Assistant](docs/home-assistant.md)

## 源码导航

| 目录 | 内容 |
| --- | --- |
| [docs](docs/) | 部署、接入协议、插件文档与[构建说明](docs/build.md) |
| [crates](crates/) | Core、网桥、音频引擎、发现、连接和客户端共享库 |
| [apps/web](apps/web/) · [packages/sdk](packages/sdk/) | 内置网页客户端和 TypeScript SDK |
| [macos](macos/) · [android](android/) | Swift 客户端、菜单栏网桥和 Android 原生客户端 |
| [plugins](plugins/) · [integrations](integrations/) | 音源、适配器和第三方集成 |
| [deploy](deploy/) · [scripts](scripts/) | 安装、构建、校验与打包脚本 |

主项目按 [AGPL-3.0-or-later](LICENSE) 发布。独立组件、资源与第三方依赖保留各自的许可，见 [许可说明](NOTICE.md)。
