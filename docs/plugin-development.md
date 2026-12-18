# Python 插件开发与交付

插件 API v1 保持兼容。完整合同见 [Core 插件 API](core-plugin-api-v1.md)。插件是用户明确安装的可信 Python 程序，权限等同 Core 用户，不是沙箱。

## 不依赖 Core 的开发工具

仓库入口 `scripts/plugin_dev.py` 与 WebUI 下载模板里的 `plugin_dev.py` 使用同一实现。SDK 仅依赖 Python 标准库，提供方法注册、JSONL 请求关联、请求／输出上限、错误脱敏和独立配置读取。

```sh
python3 scripts/plugin_dev.py init my-plugin --kind extension --output /tmp/my-plugin
python3 scripts/plugin_dev.py check /tmp/my-plugin
python3 scripts/plugin_dev.py pack /tmp/my-plugin --output /tmp/my-plugin.zip
```

`init` 不覆盖已有目录。可选 `--kind source` 创建音源骨架；它只返回空搜索，须自行实现有授权的平台能力再发布，不会伪造已有歌曲、账号或可播放 URL。扩展模板使用 Core 提供的曲库数量摘要，可以离线完成真实运行测试。

下载后的模板也能独立检查、打包：

```sh
cd /path/to/my-plugin
python3 plugin_dev.py check .
python3 plugin_dev.py pack . --output ../my-plugin.zip
```

检查包括清单字段、闭合且有界的 schema、权限／效果、RPC 清单一致性、健康状态，以及声明 `contract_probe_v1` 时的实际方法表。子进程使用新的临时数据目录，剔除环境中的 token／secret／password／API key，丢弃 stderr，stdout 最多 128 KiB、默认 8 秒超时，每种结束路径均 kill/wait。命令行检查器的软件验收环境为 macOS／Linux，Windows 管道适配尚未实机验证。

打包拒绝链接和超大包，排除隐藏文件、开发环境、数据目录和 `configuration.json`；发布完整 ZIP，不覆盖已有包。依赖应显式固定在 `requirements.txt`，安装依赖仍需 Core 的明确选项。不要把平台登录、密钥、已运行的数据目录或编译后二进制放进包。

## 在线歌手头像

搜索结果请在 `provider_data.artist_credits` 中提供稳定的歌手 ID 和姓名。有歌手本人头像时可以附上 `image_url`。缺少头像的音源可以声明 `artist_profile_v1`，由 Core 在用户浏览对应卡片时按需调用 `artist_profile`。有明确的 `artist_id` 时，返回的 `id` 必须与请求一致。缺图时留空，避免把专辑封面当成歌手头像。

客户端直接使用 Core 返回的图片地址。对 `/api/v1/portraits/{id}` 的请求使用当前 Core 登录会话，并支持 ETag 条件请求。只取头像时按用户配置的头像来源顺序查找，完整简介和手动选择仍由歌手资料页管理。

## 在 WebUI 验证

核心设置 → 插件扩展 →「插件开发工具」可以下载模板、查看命令，并对已安装插件运行合同检查。Core 会用空数据目录执行实际包清单、完整 schema、RPC 清单和健康探测；不提供已安装插件的账号状态，不改变插件启用状态，不影响持久登录目录。检查并发最多两个，最长 25 秒；浏览器断开后有界检查仍完成临时目录与进程清理。

安装 ZIP、升级、回退和启停沿用现有入口。新功能不能只改 UI 清单：声明的每个方法必须实际实现，并使用可验证的输入／输出和权限。Core 扩展返回建议不会自动执行宿主修改。

## 推荐的插件仓库检查流程

1. 在干净环境执行 `python3 plugin_dev.py check .`，再运行插件自己的测试。
2. 使用模拟平台测试分页、账号切换、限流、错误和取消，确保秘密不进入日志。
3. 用 `pack` 生成 ZIP，在独立 Core 中安装、调用、升级和回退。
4. 标注能力、API 范围、授权要求、依赖、许可证与发布变更；实际格式由 Core 检验，不能把扩展名当成无损证明。

`core_api` 使用 SemVer 范围；Core 安装流程的 Rust 校验是最终兼容性判定。本轮提供本地 SDK、工具、模板和显式检查，没有接入自动远程插件商店或无授权自动更新。


## 注册与兼容

- 普通扩展在 `extensions` 描述动作、授权范围、效果、输入输出和所需上下文。用 `@plugin.extension("summarize")` 注册处理函数，接收 `inputs, context`，返回与输出结构匹配的对象。SDK 负责组装 `extension_invoke` 的版本和结果。Core 验证调用权限与输入输出，提议类动作不自动执行。
- 音源插件在 `capabilities` 声明能力，用 `@plugin.method("search")` 等注册 RPC。仓库和下载模板使用同一份 [能力与 RPC 对照表](../crates/core/src/plugin_assets/source_methods.json)。每个映射均须实现。平台登录参数、质量选项在清单描述，勿在客户端按插件 ID 分支。
- 两种新模板均启用 `contract_probe_v1`。自有框架的 `contract` 须返回 `version=1` 和无重复的 `methods`，普通扩展另外返回与清单一致的 `extensions` 名单。未声明探测的旧 v1 插件仍可加载，检查结果不会显示方法已验证。所有插件的 `manifest` 应答须与包内 JSON 一致，`health` 须在空数据目录下返回 `status=ready`。账号未登录可另报 `authenticated=false`。
- 安装前仍由 Core 检查版本范围和兼容性。不要把凭据、缓存或用户配置打进 ZIP。框架运行时依赖需在部署环境中备齐。健康检查不应触发平台登录或取流。

## 可重现的音源场景

新增音源模板声明 `contract_probe_v1`，SDK 自动报告已注册方法。只在实现后声明对应能力；例如声明 `resolve` 而未注册该方法，检查和安装都会失败。旧插件未声明此可选能力时保持兼容。

```sh
python3 scripts/plugin_dev.py check /path/to/my-source --scenarios /path/to/cases.json
```

场景文件是最多32项、128 KiB的JSON数组：

```json
[
  {"method":"search","params":{"query":"fixture","page":1},"expected":{"total":0}},
  {"method":"unsupported_test_method","expected_error":"plugin_request_failed"}
]
```

`expected` 核对顶层字段；`expected_error` 核对插件实际错误分类。曲目目录响应额外验证来源与ID归属。检查仍使用空临时数据目录，不读取安装账号；插件应提供可重复的模拟平台／测试夹具，不把真实凭据写进场景文件。工具保留超时、输出大小与进程kill/wait限制，输出只列本次实际执行的检查。

仓库 `multi_provider` 回归在独立Core中实际安装两个ZIP，覆盖来源隔离、歌单、推荐、票据播放、下载权益／文件字节、禁用、升级回滚和旧账号任务拒绝；地址过期与冷却、前台优先、取消与空闲进程收尾另有定向回归。这是软件合同验收，真实多平台／多账号的权益和平台策略仍须后续E01验收。
