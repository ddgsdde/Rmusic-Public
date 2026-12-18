# R-Music Home Assistant 集成

每个核心音区对应一个 `media_player`。支持状态推送、断线重连、播放／暂停／停止、上一首／下一首、定位、音量／静音、重复／随机、曲库分页浏览、队列追加／插入下一首／立即播放／替换／清空。不会宣称尚未验证的同步分组或广播能力。

## 本地安装

1. 用管理员账号打开 Web 的「Core 设置 → 连接与访问」或 Mac 的「访问凭证」。在 Home Assistant 区域下载安装包，填入推荐权限，生成仅包含 **read、control** 的独立凭证。ZIP 不含服务器地址或密钥。
2. 将 ZIP 解压到 HA 配置根目录，确认目录为 `custom_components/rmusic/manifest.json`，重启 HA。
3. 「设置 → 设备与服务 → 添加集成 → R-Music」，填写核心 URL 和凭证。例：`http://192.168.1.20:7800`、`https://music.example.net/music`。
4. 证书验证默认开启。优先使用可信 HTTPS，HTTP 仅限可信局域网。凭证撤销后可重新认证。0.2.0 需要配套 Core 的 `/api/v1/integrations/home-assistant` 接口，连接检测只读取权限和音区。地址变更请使用重新配置，Core ID 必须一致。旧版条目需在原地址先完成一次身份绑定。
5. 音源目录来自已启用且支持播放解析的插件。日常只加载音区摘要，打开播放队列时再读取同一版本的分页数据。

```powershell
python integrations/home_assistant/package.py --output artifacts
```

`rmusic-home-assistant.zip` 可解压到 HA 配置根目录。`rmusic-hacs-repository.zip` 包含独立仓库根目录结构（`hacs.json`、`custom_components`、README）；后续发布为用户自己的 GitHub 集成仓库后，才能在 HACS 添加自定义仓库。

## 服务示例

```yaml
action: media_player.play_media
target:
  entity_id: media_player.r_music_living_room
data:
  media_content_type: music
  media_content_id: "曲库中实际的 Track ID"
  enqueue: replace
```

`enqueue` 支持 `add`、`next`、`play` 和 `replace`。曲库浏览按 100 首分页，避免百万首曲库一次加载；播放队列浏览最多显示前 1000 首。更多查询通过核心公开 API 完成。HA 只控制音区，实际声音由该音区选定的客户端或网桥播放。

## 验证范围

`python -m unittest discover -s integrations/home_assistant/tests -v` 检查真实本地 HTTP／WebSocket 通信、路径前缀、Token 失效、队列参数及封面鉴权。安装 Home Assistant 后会额外检查播放器平台导入、凭证表单与紧凑队列插入逻辑。隔离的 HA Core 2025.12.0 与开发 Core 已验证配置、音区实体、浏览、追加及插入下一首、重复添加、重新配置和卸载。实际家庭主机、浏览器界面和硬件播放需单独验收。

证书例外只作用于配置的核心；外部专辑封面始终使用正常 HTTPS 校验，API 凭证不会发往外部封面服务。停止／卸载集成会取消事件订阅；断线立即标记不可用，并以最大 60 秒退避重连，30 秒轮询作为状态修复。

接口依据：[HA media_player](https://developers.home-assistant.io/docs/core/entity/media-player/)、[配置流](https://developers.home-assistant.io/docs/core/integration/config_flow/)。最低目标 HA Core 2025.12，后续版本应执行完整集成回归。
