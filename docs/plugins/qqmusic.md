# QQ 音乐音源

独立 Python 进程，插件版本以 `manifest.json` 为准，依赖固定为 `qqmusic-api-python==0.8.2`。上游采用 GPL-3.0-or-later；本插件按同许可证分发，核心通过 JSON Lines RPC 调用。更新 ZIP 包含完整 `LICENSE`，不包含凭证或运行环境。

## 歌词匹配回归

在本目录运行 `python3 -m unittest test_lyric_matching test_lyric_timing test_provider`。变更匹配规则后，再用相同曲库、种子和独立匿名限流目录串行跑两版。保持曲库不变，逐行比较样本标识，核对新增命中的录音、丢失项和错误。示例命令如下。

```sh
python3 benchmark_lyrics.py /path/to/library.db --state /path/to/anonymous-budget --limit 40 --seed batch-v1
```

脚本只读本地可用曲目，直接请求插件，不使用 Core 歌词缓存、登录态或相邻曲目提示。只输出匿名样本标识、结果类别、耗时和汇总。遇到限流会停止，未跑完的批次不能直接比较。命中要求插件确认录音且至少有两行正文。逐词和逐行分开统计。纯音乐仅依据标题或明确的平台提示识别，空响应、候选冲突和接口异常仍计入未命中。命中率不代表人工听校准确率。

## 已确认专辑／歌手目录

`related_catalog_v1` 接本地版本识别后按稳定专辑／歌手MID浏览；匿名资料进程、每页30首、共享限流，目录成员归属不符拒绝。标签／时长筛选不是音频指纹验证。

### 可选客户端匿名获取

0.1.22 的 `public_metadata_v1` 描述／解析公开歌手与专辑资料，不读取凭据、不发网络请求；客户端完成匿名 HTTP，验证结果回填 Core。`related_catalog.skip_profile` 供该路径避免重复请求简介，目录仍由插件校验。失败仍走 Core 原有路径；公开接口有地域／频率限制时不保证直连可用。发布包必须同时包含 `public_metadata.py` 与 `qq_artwork.py`。
