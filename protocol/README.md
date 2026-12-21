# R-Music Bridge Protocol 1.0

2026-12-20 · 本规范定义已有网桥 WebSocket 上的能力协商、命令选择和增量状态。线上标识为 `rbp`。沿用 `protocol_version: 1`，不增加端口、连接或额外握手。Core 和网桥共用 [协议模块](../crates/remote/src/bridge_protocol.rs)。接入步骤见 [嵌入式指南](../docs/embedded-bridge.md)。

## 会话和能力协商

1. 通过已有 mDNS 发现和 LAN 配对获取凭证。每台设备持久化自己的身份密钥，重连复用，禁止克隆。绑定已验证的 Core 身份。Bearer 凭证、挑战和拉流票据不得写入日志。
2. 用设备凭证连接 `/api/v1/bridge/events`。控制帧使用 UTF-8 JSON 对象，每个文本消息一个对象，最大 128 KiB，每连接至多 64 个端点。HTTP 音频拉流不得阻塞控制收发或 Ping/Pong。
3. 每个 `register` 顶层必须有 `rbp`，并在 `endpoint.bridge_version` 上报网桥软件版本。本次各平台统一为字符串 `1.0.0`，后续按实际运行版本上报。使用三个点分十进制分量，每段 1–9 位，除零本身外无前导零。软件版本独立于协议版本，不能用软件版本推断硬件能力。必填整数 `major:1`、非负整数 `minor` 和单一 `transport`。可选布尔 `signal_delta_v1` 默认关闭。端点能力继续使用 `endpoint.capabilities`，不复制第二份能力表。见 [PCM 示例](examples/pcm-register.json) 和 [媒体拉流示例](examples/media-register.json)。
4. Core 校验后回复 `registered.rbp`，包含协商的 major、minor、transport、signal_delta_v1 及 Core 计算的 group。结果也出现在 `GET /api/v1/endpoints` 的 `bridge_protocol` 字段，附加 negotiated。只有对应端点收到肯定确认后才可发送增量。复用一个连接时每个端点独立协商。
5. 网桥必须收到对应端点的 registered.rbp 且 negotiated 为 true 才能播放，缺失确认时停止并提示升级。Core 遇到旧注册、缺少软件版本、不支持的主版本、无效字段类型或矛盾声明时回复 `register_error`，保留已有注册。可选未知键忽略，次版本取双方支持的较低值。改变既有字段含义必须升级主版本。能力更新重新注册，旧连接和旧播放实例不能延用。

## 两种数据路径，一条控制通道

| transport | 设备承诺 | Core 行为 |
| --- | --- | --- |
| pcm_pull | 声明有效的 embedded_pcm_v1 格式组合，消费 stream.path | 按硬件与用户上限选定格式，输出交错小端 PCM。保持票据、流序号及实际播放位置校验 |
| media_pull | 声明 http_pull、playback_instance，处理原生网桥的 url、队列和播放回执 | 复用现有原媒体或 Core 渲染路径。媒体格式由已有音源和输出协商确定 |

同一端点一次只能选择一条路径。使用 pcm_pull 必须保留 embedded_pcm_v1，供 Core 校验实际格式组合。media_pull 不能同时声明该项。此版本不新增线上的 FLAC、DSD 封装，不能把原媒体解码能力当成同步能力。音频按拉流背压读取，使用有界缓冲，按实际输出计数，禁止以下载字节推断出声时间。

## 状态、控制和恢复

Core 持有队列，设备持有物理输出。空闲 → 准备 → 就绪 → 播放 ⇄ 暂停 → 结束或停止。拒播、抢占和故障用 error 回执。已有媒体控制 play、pause、seek、stop、dsp、volume、device_volume 和状态 state 沿用原字段。设备只接受本端点的命令。暂停准备不得出声，ended 必须等待最后一帧输出。硬件音量重连以设备报告为准。遥测可选。

控制身份由当前连接、endpoint_id、zone_id、playback_id 和 track_id 绑定，回执使用 core_playback_id。PCM 路径额外匹配 stream_epoch。重注册、断线或重启使旧基线失效。收到新流要取消旧请求和旧回调。恢复必须重新取得有效授权。不得凭旧票据或旧计划重新出声。设备忙时保留现有输入，不静默抢占。

## 可选增量 signal_delta_v1

只对协商成功的普通播放 state 生效。只有 signal_path 可以省略。第一帧附完整对象及非零整数 signal_revision。同会话、端点、音区、曲目、播放实例、流序号、状态、采样率均相同且路径未变时，后续帧可只带相同 revision 和其余实时字段。内容变化、暂停恢复或身份变化立即发完整帧并换 revision。持续发送时至多每 2 秒刷新一次完整基线。不得压缩 ended、error、组合队列、时钟及最终回执。

Core 只从同一有效播放的上一份完整快照补回同版本路径。不匹配则只处理合法进度，等待完整帧，绝不使用其他播放实例的路径。无需额外确认或重发队列。见 [连续状态示例](examples/signal.json)。

## 设备组合

电脑与嵌入式设备可以混合组合。两种路径共用同一计划、队列、门控和回执。Core 根据能力生成 group。仅声明 embedded_pcm_v1 的设备保持单音区。声明 pcm_group_v1 且满足全部同步要求的设备保留 pcm_pull，按 [PCM 组合接入指南](pcm-groups.md) 实现。浏览器、移动控制端和虚拟组不能作为物理成员。

完整示例见[组合注册](examples/group-register.json)和[对应确认](examples/group-registered.json)。必要能力为 http_pull、playback_instance、continuous_pcm、scheduled_start_v1、scheduled_queue_v1、group_output_v2、group_output_final_v2、measured_listens_v2、host_clock_v1、device_clock_v1、programme_clock_v1。注册通过只说明可被选择。Core 仍检查在线状态、独占占用、时钟有效期、队列与输出反馈；没有实测时钟不能提交起播。

复用 clock_probe / clock_reply 和设备时钟采样，按同一时刻绑定设备帧及节目帧。prepare_start 只预缓冲，回报 start_state。全部成员准备完成后由 Core 将共同目标时刻映射到各自单调时钟并发出 commit_start。取消使用 cancel_start。过期、时钟代数变化、拒绝或超时必须停止该计划，不擅自转为单独播放。漂移校正须另行协商，软件重采样不能声称 Bit Perfect。

## 兼容验收

- 拒绝旧端注册和旧服务端确认、错误版本、矛盾格式、重注册和跨连接回执。
- 未协商不得发送增量。丢失基线、换曲、重复曲目、暂停、定位、晚到状态和断线后不能复用错误路径。
- 验证 PCM 无遥测播放与移交、过期票据、音量和手动格式上限。验证组合创建、撤销和同步调度。
- 软件测试不证明硬件出声同步。设备交付前用同源测试信号测量模拟输出偏差、长期漂移、欠载、重连和抢占。

## 固件开发参考

- [注册帧结构](registration.schema.json) 校验显式协商部分，格式组合与权限仍须交由 Core 验证。成功响应见 [PCM](examples/pcm-registered.json) 和 [媒体拉流](examples/media-registered.json)。注册失败保留前一份有效注册。收到 register_error 时检查 error，禁止在显式拒绝后移除字段循环重试。
- 错误码 `rbp_required` 表示旧注册缺少 rbp，`invalid_bridge_version` 表示软件版本缺失或格式无效，`invalid_rbp_offer` 表示字段缺失、类型错误或传输名未知，`unsupported_rbp_version` 表示版本不支持，`rbp_transport_mismatch` 表示 PCM 能力与命令路径矛盾，`rbp_media_capabilities_required` 表示缺少 HTTP 拉流或播放实例支持。旧格式校验仍会给出原来的文字错误。
- [组合实现清单](synchronization.md) 与 [时钟往返示例](examples/clock.json)。单音区固件不必实现时钟协议。
