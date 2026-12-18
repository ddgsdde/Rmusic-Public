# 许可和第三方组件

R-Music 主项目按 [GNU AGPL v3 或更高版本](LICENSE) 发布。各独立组件的清单、源码头和附带许可继续适用。[仓库初始 MIT 文本](licenses/initial-repository-MIT.txt) 单独保存。

- [QQ 音乐](plugins/qqmusic/LICENSE) 和网易云元数据插件采用 GPL-3.0-or-later。AirPlay 适配器采用 MIT。
- [音频依赖](crates/audio/licenses/adaptive-sync/)、[网页许可](apps/web/public/licenses/)、[网页第三方声明](apps/web/public/third-party/)、[HQPlayer 控制协议声明](crates/bridge/NOTICE-HQPlayer-Control.txt) 和[其他许可](licenses/)随源码保留。
- 镜像使用 Debian、Python、FFmpeg、[Chromaprint](https://github.com/acoustid/chromaprint) 和 [lego](https://github.com/go-acme/lego)。具体版本和获取方式见 [Dockerfile](Dockerfile)、[依赖锁定](deploy/nas/constraints.txt) 和安装脚本。
- Apple Music、QQ 音乐等名称用于描述兼容服务。发行包不提供服务账号、曲库、订阅、Apple Wrapper 或 HQPlayer 引擎。请按相应服务条款使用。
