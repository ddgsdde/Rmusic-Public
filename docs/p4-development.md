# R-Music 播放器开发入口

家庭网络请按 [RBP 1.0](../protocol/README.md) 注册。P4/C5 可以先实现 [PCM 单音区](embedded-bridge.md)，再按 [PCM 组合](../protocol/pcm-groups.md) 增加同步，沿用 pcm_pull。

这份源码包含 Android 原生客户端、Core、网桥参考实现及协议测试。家庭 Wi-Fi 模式可先用模拟端点验证。P4/C5 固件、PCB、手机 Wi-Fi Aware 传输与自动网络切换仍待开发。

## 从哪里开始

| 开发任务 | 文件 |
| --- | --- |
| 先跑通一次完整播放 | [网桥集成测试](../crates/core/src/embedded_bridge_tests.rs) · [消息及字段](embedded-bridge.md) |
| 发现与配对 | [mDNS](../crates/discovery/src/lib.rs) · [网桥客户端](../crates/bridge/src/lan_join.rs) · [Core 授权](../crates/core/src/lan_bridges.rs) |
| 实现固件端签名与解密 | [身份签名](../crates/remote/src/identity.rs) · [设备凭据封装](../crates/remote/src/lan.rs) · [注册测试](../crates/core/src/remote_access_tests.rs) |
| 协商格式、拉流和设备快照 | [嵌入式网桥](../crates/core/src/embedded_bridge.rs) · [WebSocket](../crates/core/src/events.rs) · [渲染](../crates/core/src/transcode.rs) |
| 家庭队列和移交 | [音区](../crates/core/src/zones.rs) · [移交](../crates/core/src/zones/transfer.rs) · [整体 API](../crates/core/src/openapi.rs) |
| Android 接入 | [原生工程](../android/) · [播放运行时](../android/app/src/main/java/com/rmusic/nativeapp/playback/PlaybackRuntime.kt) · [媒体服务](../android/app/src/main/java/com/rmusic/nativeapp/playback/PlaybackService.kt) |
| 手机的 Core 通信、媒体和 JNI | [core-client](../android/core-client/src/main/) · [media](../android/media/src/main/) · [Rust JNI](../crates/android-core/src/lib.rs) |

## 开发环境

保持工作区根目录和 Cargo.lock 不变。Android Studio 打开根目录下的 `android/`，Gradle 会调用上层的 Rust 工程。安装 JDK 21、Android SDK 36、NDK r28、Rust 和 FFmpeg。终端内确认 `JAVA_HOME`、`ANDROID_HOME` 以及 Cargo 路径可用。以下命令从仓库根目录运行。

```sh
# Android ARM64 调试版
rustup target add aarch64-linux-android
(cd android && ./gradlew --max-workers=2 :app:assembleDebug -PrmusicAndroidAbis=arm64-v8a)

# Core 的模拟设备测试，不需要连接 NAS 或实物
CARGO_INCREMENTAL=0 cargo test --locked -j 2 -p rmusic-core --bin rmusic-core -- embedded_bridge lan_bridge_enrolls

# macOS 临时开发服务，默认只监听 127.0.0.1:18864
RMUSIC_DATA_DIR="$(mktemp -d)" RMUSIC_BIND=127.0.0.1 RMUSIC_PORT=18864 RMUSIC_DISCOVERY=0 CARGO_INCREMENTAL=0 cargo run --locked -j 2 -p rmusic-core --bin rmusic-core
```

若要同时构建 x86_64 模拟器版本，安装 `x86_64-linux-android` Rust 目标并去掉 ABI 参数。当前开发脚本关闭局域网发现。上板时使用独立的测试 Core 和测试音区，按真实网络配置发现及绑定地址。开发包附带的 OpenAPI 文件可离线查看。运行时的接口定义位于 `/api/v1/openapi.json`。

## 固件实现顺序

1. **先跑家庭模式。** C5 加入路由器，P4 负责播放缓冲、状态机和 I²S。先验证 P4 与 C5 的网络分工，再决定是否经 SDIO 透传。用稳定设备密钥产生端点 ID。首次配对核对 Core 身份，换网后坚持验证该身份。
2. **核对签名字节。** 按 `Enrollment` 结构体声明顺序序列化紧凑 JSON。签名输入包括 `identity.rs` 中的域标识和末尾的 NUL 字节。端点 ID 的哈希输入为已编码的公钥字符串。签名公钥和临时加密公钥的 Base64 编码方式不同，按两个参考模块分别实现。验证 Core 响应签名后再解密凭据。
3. **只声明实测组合。** 先跑 44.1/48 kHz 双声道 16 位，随后验证 24 位。先完成不带任何设备快照的播放。每个新流丢弃旧缓冲，按实际输出回报位置，收到曲终回执后由 Core 决定下一首。设备快照可稍后加。
4. **验证硬件。** 24 bit / 96 kHz 双声道的紧密 PCM 每秒 576,000 字节，192 kHz 为 1,152,000 字节。2 MiB 纯 PCM 缓冲约能保存 3.64 或 1.82 秒。预留网络和 DMA 空间，按 I²S 时隙宽度另算 DMA 占用。检查声道、符号扩展、LRCK、欠载与暂停静音。软件字节比对只验证传输。
5. **再做手机直连。** 先验证手机正常联网时 Wi-Fi Aware 数据通道能否持续传输，再考虑 C5 SoftAP 兼容路径。外出时手机负责音源和队列，家庭模式下 Core 负责。P4 始终只接受一个音源。回家时等目标音区就绪再移交，失败保留原播放。离线队列需另外做曲目匹配和听音记录去重。

## 首轮验收

- 两个不同采样率的文件按默认策略连续播放，拒绝未声明的组合。
- 连续拖动、同曲重播、重新注册后，旧票据和旧曲终回执均无效。
- 不发送电量、信号、缓冲和设备型号也能播放与移交。上报时对照 `device_telemetry` 检查时间戳。
- 测试关屏、断网、低电量和手机离开，核对是否双播、误切外放或重复计算时长。
