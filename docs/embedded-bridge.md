# 便携播放器接入 Core（embedded_pcm_v1）

## RBP 1.0 接入选择

先读[统一网桥协议](../protocol/README.md)。推荐从下方 `pcm_pull` 单音区示例起步，保留 `embedded_pcm_v1` 及实际可用的格式组合。每次注册必填顶层 `rbp` 和 `endpoint.bridge_version`。本次网桥软件版本为 `1.0.0`。必须校验返回的端点 ID、协议版本、`registered.rbp.negotiated=true`、`transport=pcm_pull` 和顶层 `embedded_pcm_v1=true`。缺失确认时停止并提示升级，重连后重新协商。

需要和电脑网桥组合时，保留 PCM 格式表与 pcm_pull，按 [PCM 组合同步开发指南](../protocol/pcm-groups.md) 实现 pcm_group_v1。旧的单音区固件可继续播放。声明能力后须校验返回的 group=true，不能因组资格生效拒绝注册。

适用 ESP32-P4 + ESP32-C5 等局域网单音区播放器。设备与 Core 在同一网络时，Core 维护队列、解码并执行音区 DSP。手机外出直连、网络切换及设备固件独立实现。Core 不参与手机与播放器的本地链路。

## 注册

1. 发现 `_rmusic-core._tcp.local.`，核对已配对的 Core 身份。沿用 [LAN 注册](../crates/core/src/lan_bridges.rs) 的 `GET /api/v1/lan/bridge-challenge` 和 `POST /api/v1/lan/bridges`。设备保存自己的密钥。使用已认证的加密通道，日志中不要记录令牌或带查询串的 URL。
2. 可沿用 `POST /api/v1/devices/register` 登记设备清单。通过 `Authorization: Bearer <设备令牌>` 连接 `/api/v1/bridge/events`，响应 WebSocket Ping。发送下列消息，示例中的 ID 换成注册得到的稳定端点 ID。控制端可以选择已有音区或创建音区并关联该端点。

```json
{
  "type": "register",
  "rbp": {"major":1,"minor":0,"transport":"pcm_pull","signal_delta_v1":false},
  "protocol_version": 1,
  "endpoint": {
    "id": "lan-bridge:…",
    "name": "便携播放器",
    "bridge_version": "1.0.0",
    "kind": "embedded",
    "capabilities": {
      "embedded_pcm_v1": {
        "profiles": [
          {"rate_hz": 44100, "bits": 16, "channels": 2},
          {"rate_hz": 48000, "bits": 16, "channels": 2},
          {"rate_hz": 96000, "bits": 24, "channels": 2}
        ]
      }
    }
  }
}
```

收到 `registered` 且 `embedded_pcm_v1: true` 后启用。格式声明无效时收到 `register_error`，可以修正后重新注册。禁止删除能力字段后降级重试。只声明硬件已验证的组合，支持 8,000 至 768,000 Hz、16/24/32 位、1/2 声道，最多 128 组。也可用 `{"rates_hz":[44100,48000],"formats":["s16le","s24le"],"channels":[2]}` 表示全部交叉组合，两种写法选一种。

Core 按设备实际上报的整组格式选择输出。曲目字段缺失时先查已校验的音频头。能保持原采样率和精度时优先保留，允许扩位和单声道转双声道。启用 DSP 并指定采样率时，优先匹配该目标。无法匹配时，Core 在允许的组合中依次按采样率、位深、声道数取最高档并转成 PCM。旧固件可继续发送 `allow_conversion`，该字段不再限制 Core 转换。设备只接收 PCM，不接收原生 DSD 或 DoP。

用户可在输出配置中指定 `max_sample_rate`、`max_bit_depth` 上限和 `channels` 声道数。Core 拒绝超过硬件能力或没有可用组合的配置，保存的限制在下一次起播时生效，重连后依然有效。设备能力变化时请重新注册。如果新能力与旧限制没有交集，Core 暂停并提示调整。输出参数只描述传输格式，不能据此确认硬件 Bit Perfect。

在线目录可能只有音质标签，采样率字段为 0 表示尚未解析。Core 按音源和曲目 ID 批量读取已经校验的格式，并在下一首预加载时优先使用完整缓存文件。不会因为打开歌单就逐首下载。网桥只需使用播放指令中已选定的正数采样率。

采样率转换优先使用 FFmpeg 的 SoXR 引擎，精度参数为 33，启用 Chebyshev 选项。缺少该引擎时使用 Kaiser 窗 sinc 滤波和精确有理数相位。降位深或重采样、混音、DSP 处理后输出 16 或 24 bit PCM 时，在最后一次量化前加入三角分布抖动。同规格原样路径不加抖动。上述处理均在 Core 完成，固件不需要实现重采样。

## 播放

```json
{
  "type": "play", "endpoint_id": "lan-bridge:…", "zone_id": "z",
  "playback_id": "p", "track_id": "t", "stream_epoch": 7,
  "position": 0, "start_frame": 0, "paused": false, "volume": 0.6, "muted": false,
  "stream": {
    "path": "api/v1/native-pcm/t?ticket=…&core_render=true&stream_epoch=7&rate=96000&bits=24&channels=2&start=0",
    "rate_hz": 96000, "bits": 24, "channels": 2, "format": "s24le"
  }
}
```

- 收到带 `stream` 的 `play`、`seek`、`dsp` 时取消旧 HTTP 请求并清空旧缓冲。只接受当前连接、当前流序号的数据。将 `path` 拼到已验证的 Core 根地址（保留部署前缀），原样 GET。票据在 120 秒内可建立请求，绑定会话、端点、音区、曲目、播放实例、流序号、格式和起点。切换后旧票据不能重拉。不要把它用作原文件或其他转码的凭证。
- 检查 HTTP 200 和 `X-RMusic-Native-PCM: v1;rate=96000;bits=24;channels=2`。响应为有符号小端交错裸 PCM，24 位每样本 3 字节。按完整帧重组，不能假定每个 HTTP 分块正好是整帧。`start_frame` 是输出时钟上的目标帧，底层沿用现有按秒定位的解码器。
- 处理 `pause`、`stop`、`volume`，设备负责执行音量及静音。收到 `paused:true` 时仅准备，不出声。播放交接时准备完成，回报下例中的 `status:"paused"` 和 `ready:true`。不要求附带信号路径或电量。
- 沿用播放控制回执。进度使用实际输出位置（秒），缓冲播放完毕才发 `ended` 让 Core 切歌。故障发送 `type:"error"` 和 `error` 字段。各回执带上相应流的身份字段，过期回执会被忽略。网络重连后需要新播放命令。

```json
{"type":"state","zone_id":"z","track_id":"t","core_playback_id":"p","stream_epoch":7,"status":"playing","position":1.25}
```

## 可选设备数据

可以完全不发，也可只发已知的字段。在同一网桥 WebSocket 上发送独立快照，无需开启播放或声明额外能力。

```json
{
  "type":"device_telemetry","endpoint_id":"lan-bridge:…",
  "state":{
    "model":"P4 + C5","firmware":"0.1","battery_percent":68,"charging":false,
    "wifi_rssi_dbm":-53,"buffer_ms":420,"underruns":0,"uptime_s":900,
    "output_rate_hz":96000,"output_bits":24,"slot_bits":32,"channels":2
  }
}
```

Core 只接受当前连接自己端点的快照。忽略未知或越界字段，全部无效时保留原快照。每秒最多接受一次，建议变化时或每 15 至 30 秒发送一次。有效快照整体替换，缺失字段表示未知。实际输出、有效位深和时隙宽度均由设备自行测量，不用于推断播放进度或授予验证标识。

读取 `GET /api/v1/endpoints` 的 `items[].device_telemetry`，或订阅同名事件的 `data.endpoint_id` 和 `data.state`。使用 Core 添加的 `reported_at_ms`（Unix 毫秒）判断新鲜度。仅保存最近一次内存快照，正常断开和重新注册时清除，不写入曲库或聆听历史。
