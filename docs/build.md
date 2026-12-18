# 从源码到发行包

[发布工作流](../.github/workflows/release.yml) 在 main 收到提交时自动运行，也可以在 Actions 里选择 main 手动运行。产品版本按工作流运行编号递增，单个组件、插件和协议保留其自身的版本号。

| 构建环境 | 任务 |
| --- | --- |
| Ubuntu 24.04，AMD64 和 ARM64 | 从 Rust 构建 Web DSP、Core 和 ALSA 网桥。从 Node 构建 Web。检查容器首页、接口、初始化令牌文件和插件环境，导出可离线导入的镜像、DEB 和归档包 |
| Ubuntu 24.04，JDK 17、SDK 36、NDK r28 | 编译两个 ABI 的 JNI 和 Android release，用独立密钥签名并核验证书 |
| Apple Silicon，Xcode 27 | 编译 macOS Rust 运行时与 Swift 应用，校验签名和两个 DMG |
| Windows x64 | 编译 WASAPI 网桥并检查编译信息，打包 EXE 与安装器 |
| Python 3.13 | 验证插件契约，打包各插件、SDK、Home Assistant 和部署文件 |

发布任务收齐各平台产物后检查必需文件、ZIP 可读性和 SHA-256，再创建 GitHub Release。独立的发布任务随后同步到 GHCR，失败时已发布的离线镜像仍可使用。Core 镜像地址为 `ghcr.io/ddgsdde/rmusic-public/core`，使用版本号或 `latest` 标签。NAS 安装器从 Release 获取同一镜像的导出文件，不依赖 GHCR 的匿名访问权限。

## 维护发行

- GitHub Actions 需要写入本仓库 Release 和 Packages 的权限。只有受信任的维护者可以更新 main 和工作流。
- Android 使用仓库的 Actions Secrets `RMUSIC_ANDROID_KEYSTORE`（base64 编码的 PKCS12，别名 rmusic）和 `RMUSIC_ANDROID_PASSWORD`。离线备份原始私钥，不把签名文件、密码或账号写入 Git。已有安装的覆盖升级需要保持签名一致。
- 源码修改后从 Actions 查看失败任务和日志。组件检查失败时不更新正式 Release，修复后重新推送。下载与安装请始终使用同一版产物。
- 开发 Web 时先安装 Rust 的 `wasm32-unknown-unknown` 目标并运行 `python3 scripts/build_audio_wasm.py`，再在 `apps/web` 运行 `npm ci` 和 `npm run dev`。构建镜像时自动执行 DSP 编译。
- Core 入口为 `crates/core/src/main.rs`，Android Studio 打开 `android/`，Mac 使用 `macos/Package.swift` 和独立的 `macos/Cargo.lock`。Rust 构建固定 Cargo.lock，使用 `CARGO_INCREMENTAL=0` 和两个并行任务。开发环境应使用独立数据目录、端口和测试账号。
