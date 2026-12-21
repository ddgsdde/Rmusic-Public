# ESP32 与电脑网桥混合播放 · RBP 1.0

适用于 ESP32-S3 音箱和 P4/C5 播放器。软件版本为 `1.0.0`。电脑继续用 `media_pull`，嵌入式继续用 `pcm_pull`。两者共用 Core 的组合音区、曲序与起播时间。嵌入端无需新增原文件解码器。先完成[独立播放与设备配对](../docs/embedded-bridge.md)，再实现下列流程。

## 1　注册与准入

对照[组合注册](examples/pcm-group-register.json)和[确认](examples/pcm-group-registered.json)。保留原端点 ID、密钥及真实的 `embedded_pcm_v1.profiles`，示例仅列一个格式。实现完整的[同步能力](README.md#设备组合)后加 `pcm_group_v1:true`。不得复制示例中的假 ID、格式或票据。每个物理端点单独注册。

- 校验返回的端点 ID、协议版本、`embedded_pcm_v1:true`、`rbp.negotiated:true` 和 `rbp.transport:"pcm_pull"`。Core 返回 `rbp.group:true` 后才可加入组。收到 false 时保留独立播放，检查缺少的能力。
- S3 已有实现请检查 `main/musicpower/rmusic_protocol.c` 的 registered 分支。去掉“group 必须为 false”的硬编码，分别记录协商结果和组合资格。固件还没有定时输出、连续曲序、时钟及最终回执时，保持单音区声明。
- WebSocket 负责控制和反馈。HTTP 使用同一局域网 Core 的部署前缀，POST 携带已配对网桥的 Bearer 凭证和 JSON。只访问自己的成员音区，不能将虚拟组 ID 当作成员音区 ID。LAN 凭证不用于外网。物理音量及单位始终以硬件反馈为准，重连不恢复历史音量。

## 2　对时与起播

[时钟交换](examples/clock.json)按数组逐条收发。[会话示例](examples/pcm-group-session.json)每个键是一条独立消息或 HTTP 正文，不整体发送。时间用同一单调时钟和 64 位整数纳秒，ESP 定时器的微秒值先转 64 位再乘 1000。启动或时基失效时换新的 host_clock_id。

1. 收到 `clock_probe` 立即记 t2，回复前记 t3，原样回显 t1、probe_id、core_clock_id。Core 记 t4。往返时间为 (t4−t1)−(t3−t2)，设备相对 Core 的偏移约为 ((t2−t1)+(t3−t4))/2。设备直接使用下发的本地 deadline，切勿再加一次偏移。
2. 收到 `prepare_start` 检查音区、实例、完整 start、代次和 expires_host_ns。若 AirPlay 或 USB DAC 正占用，保持当前输入，回 `start_error`，带 version=1、endpoint_id、zone_id、core_playback_id（起播实例）、原 start 和简短 error。预取失败、时钟失效或格式不支持同样处理。
3. 以 prepare_request 为正文 `POST /api/v1/zones/{zone_id}/prepare`。核对 accepted、measured_version=2、from_playback_id 和 group_start_id。**group_start_id 等于 start.plan_id，响应的 plan_id 用于曲目交接**。起播曲取 prepare_start.stream，后继取 items[].stream。按原样 GET 相对路径 stream.path，保留前缀与查询串。流已从 start_frame 开始，不能重复跳过。拉流票据有效期 120 秒，长曲临近换曲时可重发 prepare 取得新地址，检查实例再用。禁止记录票据或把上首的连接用于新实例。
4. 准备好 I²S 和缓冲才发 ready。sample_rate 等于 stream.rate_hz，programme_frames_played 为 0。buffered_frames 必须达到 min_buffer_frames（向上取整 150 ms，48 kHz 为 7200 帧）。确实读到完整短尾才可用 buffer_complete=true 且至少一帧。每帧包含所有声道。未提交时可预热静音，不消耗节目帧。
5. Core 等全部就绪并重新检查校准。准备期间额外发送至多 3 次探测，采用最近 6 秒内往返最快的有效样本。网络往返时间只用来预留起播时间。设 R 为各成员所选样本中最大的往返时间，混合组留量为 500 ms + 2R + min(4R, 500 ms)。等待期间继续填充有界缓冲。收到 `commit_start` 复核原 start、实例和 deadline_host_ns。用硬件定时器或输出回调在目标时刻释放，报告 released 和真实 released_host_ns。重复提交只确认一次。已超期或取消则保持静音，不迟到追播。20 ms 是 Core 释放报告的迟到保护线，不能当成允许的设备误差。

## 3　音质、弱网和时钟反馈

Core 在硬件格式表和手动上限内优先保留源格式。组内成员可用不同采样率，按各自实际输出帧换算时间。一个连续片段内保持协商输出格式。Core 已执行所需解码、转换和 DSP，设备按返回的有符号小端交错 PCM 驱动硬件，避免二次重采样或重复增益。不得靠丢帧、插帧、谎报帧数掩盖漂移。

- 网络读取、环形缓冲和 DMA 消费分开。按完整帧交付，保留跨 HTTP 块的残字节。中断只记计数与时间，JSON 和网络操作放在其他任务。队列满时暂停读取，预取下一首不得挤占当前曲的低水位。以 48 kHz、16 bit、双声道为例，净荷 192000 字节/秒，300 ms 需 57600 字节，弱网可按实测抖动与可用 RAM 预留 0.5–1 秒。长期吞吐不足应收窄声明的可持续格式，重新协商。
- 约每 200–250 ms 发送 clock，每 250–500 ms 发送 state。clock 的 device_clock.source 用 i2s_frames，timestamp_domain 和 host_clock_basis 用 monotonic。以同一次硬件观测生成计数、时间和 programme_clock。设备计数器回绕先扩展，重置或重配更换 epoch。不能拿下载位置、排入 DMA 的帧数或任务唤醒时间替代真实输出。校准 I²S FIFO、DAC 固定延迟，单独记录未能观测的模拟输出延迟。
- device_counter 与 counter、device_epoch 与 epoch 必须相同。output_frame 等于 programme.frames，累计本次门控实际输出的节目帧，跨曲不清零。source_frames 和 state.frames 为本曲本段的已播帧。position 为本段起点秒数加 frames/sample_rate。换曲更新 track_id 与 core_playback_id。静音预热或缺数填充不能记入已播帧。
- 默认混合组播放中每秒复用一次现有的帧时钟反馈。测量缺失、瞬时延迟升高、轻微相位差均不触发调速、丢帧或停组。若连续三次新鲜观测在扣除网络、投影和读取误差后仍相差超过 100 ms，Core 通过原有最终回执流程统一重缓冲，两次此类重对齐至少间隔 60 秒。100 ms 用于识别严重异常，不代表目标同步精度。手工启用严格策略的调用单独执行其设定。
- 暂停恢复、手动切歌及启动新片段时重新对时。自然换曲保持同一节目时钟，优先无缝衔接。真实欠载按原恢复流程处理。断连、时钟纪元更换、长时间没有播放进度及输入抢占仍要保护输出。
- 成员音量遵循输出配置。device 模式上报 device_volume，处理 value 或 muted 请求并原样回送 request_id 与实际 state。同步播放期间同样处理，无须更改播放实例；物理旋钮变化需主动上报。step_count 表示含首尾在内的档位数，step_index 从零起算；display_unit 为 db 时按 gain_db 显示。软件音量需声明并实现 group_volume_v1，固定模式不接受滑杆写入。重连不得沿用 Core 旧音量。

### 单设备控制与延迟提示

- 组合只提供各成员的音量与静音操作。硬件音量等待真实回报，固定输出不显示可调滑杆。音量操作不得触发重新建组或重开节目时钟。
- 控制端读取 `GET /api/v1/device-groups`，按成员的 `zone_id` 写入 `PATCH /api/v1/device-groups/{id}/members/{zone}/delay`，正文如 `{"delay_ms":-20}`。范围为 −500 到 +500 毫秒，默认 0，正值使该设备相对晚出声。Core 将各成员设置减去全组最小值，再分配起播时间。例如 −20 和 +35 相差 55 毫秒。固件只执行收到的起播时间，不能再加一次。
- 保存后下一次重新起播生效，包括暂停后恢复及跳转。不中断当前播放，不在自然衔接处强制重启。成员字段 `network_rtt_ms` 是近期校时的网络往返耗时，缺测显示未知。它不能代替声学延迟测量，也不应直接填入校正值。面板可每 10 秒读取一次，无须设备新增探测。
- 参阅 [MusicPower 静音与回执联调清单](musicpower-handoff.md)。

## 4　换曲、暂停和撤销

[自然换曲示例](examples/pcm-group-boundary.json)与会话示例中 0.25 秒取消是两条分支。示例连续播放两次同一首，必须按 playback_id 区分，分别绑定 stream_epoch。

- 下一首实际出声后 `POST /api/v1/zones/{zone_id}/handoff`。传队列 plan_id、已结束实例和当前实例实测帧。网络重试保持 request_id 和原正文，核对 applied。窗口有更多曲目时用当前实例继续 prepare。最后一首等硬件排空，再 `POST /api/v1/zones/{zone_id}/ended`。
- 收到 `cancel_start` 先核验原令牌，再撤销定时器、停止拉流、隔离旧回调，按实际已输出帧发 final 和 sequence_final。未释放的门保持零帧。暂停、定位和重启播放等待 Core 新一轮 prepare，勿复用旧 deadline。终态回执保留到确认，迟到回执用 `POST /api/v1/sync/starts/{group_start_id}/final-receipts`，含 request_id（UUID）、endpoint_id、captured_at（UTC 毫秒）、captured_host_ns、report（原始终态）。参见[回执处理](../crates/core/src/sync_start/queue/final_receipt.rs)。
- 自测运行 `python3 protocol/check_pcm_examples.py`。再用独立测试 Core 验证重复曲、短尾、暂停恢复、抢占、断网、时钟重置和过期票据。用同一采集器双通道录制两个输出的脉冲，比较起播、换曲和连续播放 30 分钟后的偏差，记录 P50、P95、最大值、欠载次数和网络吞吐。软件字节一致或计划时刻相同都不能证明 DAC 端 Bit Perfect 或声学同步。
