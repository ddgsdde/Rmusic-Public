<h1 align="center"><img src="apps/web/public/icon-192.png" width="42" align="absmiddle" alt=""> R-Music</h1>

<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b>
</p>

**Roon 的开源平替，部署在你自己的 NAS 上。** 用手机选一张专辑，让客厅音响播放。出门后，也能用 Android 或 Mac 继续听家里的曲库。

**[下载发行版](https://github.com/ddgsdde/Rmusic-Public/releases)** · [NAS 一键部署](docs/NAS.md) · [安装客户端与网桥](docs/install.md) · [文档导航](docs/README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.jpg">
  <img src="docs/images/home-light.jpg" width="100%" alt="R-Music 网页端演示曲库，展示今日推荐、最新入库专辑和播放控制">
</picture>

- **找音乐**　浏览本地收藏、Apple Music 和 QQ 音乐。每日推荐会告诉你，这首歌和你的听歌偏好有什么关系。
- **选设备**　在浏览器、Android 或 Mac 上直接播放，也可以把音乐交给 Mac、Windows 或 Linux 网桥。
- **看音质**　打开信号路径，查看从音源到输出各环节上报的采样率、位深和音频处理。

<details>
<summary>展开查看播放页与同步歌词</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/player-dark.jpg">
  <img src="docs/images/player-light.jpg" width="100%" alt="R-Music 海风播放页，显示演示曲目的封面和同步歌词">
</picture>

</details>

NAS 镜像已预装两款音源插件。使用 Apple Music 需要有效订阅并配置[私有 Wrapper](docs/plugins/applemusic.md)。

[AGPL-3.0-or-later](LICENSE) · [第三方许可](NOTICE.md) · [构建记录](https://github.com/ddgsdde/Rmusic-Public/actions/workflows/release.yml)
