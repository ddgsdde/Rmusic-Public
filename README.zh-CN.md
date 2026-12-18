<h1 align="center"><img src="apps/web/public/icon-192.png" width="42" align="absmiddle" alt=""> R-Music</h1>

<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b>
</p>

**Roon 的开源平替，为 Hi-Fi 系统打造。** 用 NAS 管理曲库，在 Android、Mac 或浏览器里选歌，通过客厅的网桥和 DAC 播放。

**[下载发行版](https://github.com/ddgsdde/Rmusic-Public/releases)** · [NAS 一键部署](docs/NAS.md) · [安装客户端与网桥](docs/install.md) · [文档导航](docs/README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.jpg">
  <img src="docs/images/home-light.jpg" width="100%" alt="R-Music 网页端演示曲库与信号路径，显示 24 bit / 96 kHz FLAC 经解码后以相同规格输出到 USB DAC">
</picture>

*信号路径示例 · 从 FLAC 到 USB DAC，逐级查看位深、采样率和处理步骤。*

- **原采样率播放**　默认不升频。兼容设备支持独占输出，原生客户端和网桥的 PCM 最高可达 **768 kHz**。
- **分音区调音**　给客厅音箱设置参数均衡、响度均衡和增益余量，书房耳机可以单独关闭 DSP。
- **多房间播放**　用 Mac、Windows 或 Linux 做网桥，在音区间移交队列。出门后可通过 [HTTPS](docs/remote-access.md) 访问家里的曲库。
- **音乐发现**　在一个应用里浏览本地专辑、Apple Music 和 QQ 音乐。每日推荐结合听歌记录和 ListenBrainz 相似曲目，让你知道每首歌为何入选。

<details>
<summary>Hi-Fi 播放规格 · 独占输出、DSD、重采样与 Bit-perfect</summary>

| 功能 | 支持范围 |
| --- | --- |
| 输出 | macOS Core Audio、Windows WASAPI、Linux ALSA。独占模式取决于设备和驱动。网页端 PCM 最高 192 kHz。 |
| DSD | 兼容的 Linux ALSA 网桥可选 DoP 或原生 DSD。默认关闭，启用前请确认 DAC 支持。 |
| 格式转换 | [嵌入式网桥](docs/embedded-bridge.md)无法接收原格式时，Core 在硬件能力和用户上限内选择输出格式。重采样优先使用 SoXR，必要时回退到 Kaiser 窗 sinc 滤波。 |
| Bit-perfect | 根据播放端上报的信息判断软件链路是否满足原样输出条件。该判断不包含对 DAC 硬件的逐位验证。 |

</details>

<details>
<summary>查看 DSP 工作区和同步歌词</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dsp-dark.jpg">
  <img src="docs/images/dsp-light.jpg" width="100%" alt="书房音区的五段参数均衡示例，显示频率响应曲线与增益余量">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/player-dark.jpg">
  <img src="docs/images/player-light.jpg" width="100%" alt="海风播放页展示演示曲目的专辑封面和同步歌词">
</picture>

</details>

NAS 镜像已预装两款音源插件。Apple Music 需要有效订阅和[私有 Wrapper](docs/plugins/applemusic.md)。

[AGPL-3.0-or-later](LICENSE) · [第三方许可](NOTICE.md) · [构建记录](https://github.com/ddgsdde/Rmusic-Public/actions/workflows/release.yml)
