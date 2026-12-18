# 网易云音乐公开资料

通过网易云音乐公开接口获取中文歌手头像和简介。插件使用 Python 标准库，无需登录或额外服务。没有已确认的平台歌手 ID 时，以歌曲、专辑、时长及单个演唱署名核对身份。遇到无法确认的同名歌手时，资料页会继续使用其他已确认的来源。

在 R-Music 的「设置与插件 → 核心设置 → 曲库与音乐源 → 歌手头像与简介优先级」调整使用顺序。此插件提供资料刮削，可与流媒体插件独立启停。

公开接口实现参考 [NeteaseCloudMusicApiEnhanced](https://github.com/NeteaseCloudMusicApiEnhanced/api-enhanced/blob/main/module/artist_detail.js)。
