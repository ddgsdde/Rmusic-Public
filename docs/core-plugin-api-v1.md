# Core 插件开放合同 v1

当前核心是插件宿主，不内置新音源。音源和扩展都是明确安装的可信 Python 包，**不是沙箱**；其文件与网络权限等于 Core 运行用户。安装／升级／回退保留独立数据目录，Core 不把会话 token 或其他插件凭据放入 RPC。

## 包与发现

ZIP 根目录为 manifest.json、provider.py、可选固定版本 requirements.txt、README 与许可证。api_version="1"、core_api 为 SemVer 范围；最大16 MiB压缩／64 MiB展开。兼容检查、独立空数据 manifest/health 探测通过后才替换，失败保留原版。pip 依赖只在显式选择时安装。新音源不需要更改 Core 的播放、歌单或搜索分支。

`GET /api/v1/plugins` 返回安装清单；普通音源可省略 kind 或使用 kind="source"。按实际能力声明 search、resolve、qualities、metadata、lyrics、playlists、playlist_tracks、liked_songs、recommendations、account_context_v1、playlist_write_v1、related_catalog_v1 等。未实现的能力不要声明。公开 HTTP／WS 合同见 OpenAPI；不是把任意 Python 方法开放成无权限 RPC。

## 音源数据

Track.id 必须以 `<插件id>:` 开头；source 必须等于插件id。recording_id 是平台的具体录音身份，不能由歌名／歌手拼接冒充跨平台认证。版本副标题、来源、声明／实际音质分别保留。Core 在导入前检查身份、分页和归属。

`related_catalog` 输入 `track`、`kind=album|artist`、`page`（从 1 开始）、`artist_id`。响应包含 `matched`、`source`、`kind`、`page`、`page_size`、`total`、`next_page`、`anchor`、`collection`、`artists` 和 `items`。目录按稳定 ID 查询，每页最多 50 首，后续页只能是下一页或 `null`。署名使用 `artists=[{id,name}]`。曲目统一在 `provider_data` 中使用 `release_id`、`artist_ids`、`artist_credits`、`provider_metadata`、`provider_replay_gain`。上游有证据时补齐 `identifiers.isrc`、`identifiers.barcode`、`identifiers.musicbrainz`。无法唯一确认发行或录音时返回 `matched=false`。

搜索、在线歌单、关联目录和推荐进入有界临时预览。点播、收藏、加入本地歌单或缓存等显式操作才把选中的曲目写入主表。音区快照使用相同的标准署名和发行字段。

`authenticated_catalog_v1` 将 `metadata`、`related_catalog`、`artist_albums` 和 `album_catalog` 指向当前已登录的插件进程。目录快照绑定账号修订，账号变更后旧页和旧专辑预览失效。公共推荐、明确声明的公开资料及图片探测仍使用独立匿名进程；未声明此能力的插件也继续匿名处理目录。

`lyrics` 返回 `{format,text,source,offset_ms,word_timing?,translations?}`。格式为 `plain`、`lrc` 或 `enhanced_lrc`，文档不超过 1 MiB。歌词容器、加密载荷和原始逐字标记由插件拆解成可读正文及标准逐字时间，Core 验证通用结构。没有可用歌词时返回空正文。

登录方式、音质选项、下载权益、歌单写入／排序等必须如实声明。账号上下文改变须返回不同 account_context，避免缓存／歌单错账号。resolve 返回有效地址、过期时间、实际格式／采样率／位深、权限／缓存许可；不能用返回FLAC扩展名代替音频验证。Core 音频缓存始终启用，预算可调整；本机开发预算为 2 GiB。指纹不会触发下载。

`login_challenge_v1` 要求插件实现 `login_poll` 和 `login_challenge`。登录返回 `verification_required` 时，提供不透明 `session_id`。客户端向 `POST /api/v1/providers/{id}/login/{session}` 提交 `{"code":"123456"}`，空字符串取消。该接口需要管理员权限及 HTTPS／原生加密连接。同一认证插件的含密码登录表单也需要加密连接。提供新验证码后，插件可继续返回 `verification_required`。

`qualities` 可以返回 `{items,track_specific,default_quality}`。`track_specific:true` 表示根据指定曲目而非清单的通用音质选项查询。每个档位可提供 `format`、`sample_rate`（Hz）和 `bit_depth`。当前账号没有可用档位时返回空 `items`。查询档位只读取音源描述，实际音频格式由播放链路确认。

## 插件配置

清单可提供 configuration_v1。它是闭合的对象schema：支持object、array、string、integer、number、boolean、enum、minimum、maximum、maxLength、maxItems、required；object必须additionalProperties=false，string必须maxLength（最多8192字节），array必须maxItems（最多1000），嵌套最多8层、每对象最多32字段。未知关键字、远程$ref和不受限结构拒绝安装。

字段 secret=true 时，GET只返回 `{configured:true|false}`，不回显值。

- `GET /api/v1/plugins/{id}/configuration`：管理员读取schema、脱敏values和revision。
- `PUT`：`{expected_revision,values}`，values按字段合并；省略字段保留原值，清空密码须明确传空字符串且schema允许。修订不匹配返回409。
- 原子写入 `<RMUSIC_PROVIDER_DATA_DIR>/configuration.json`，Unix权限0600；内容散列为修订号，避免文件和数据库两份状态在中断后不同步。保存前停旧插件进程，下次调用重新启动。

## 元数据／统计／自动化扩展

kind="extension"、extension_api="1"，extensions最多32项。每项必须声明method、kind（metadata/statistics/automation）、scope（read/library/control/admin）、effect（none/proposal）、闭合input／output schema。proposal不能使用read权限。可选context="library_summary_v1"只提供有界数量摘要，不传歌曲路径、账号或凭据。

`GET /api/v1/extensions` 发现；`POST /api/v1/extensions/{id}/invoke/{method}` 正文为input。Core检查调用者具备该方法权限、插件启用和声明、输入schema后调用；进入生命周期锁后再验证清单未变化，升级竞态返回409，调用者须重新读取声明：

```json
{"method":"extension_invoke","params":{"version":1,"method":"summarize","input":{},"context":{"version":1,"track_count":12,"source_counts":[{"source":"local","count":12}]}}}
```

插件返回 `result:{version:1,output:...}`，Core再校验output；HTTP结果包含 `host_actions_applied:false`。输入／输出最多64 KiB，RPC读取最多128 KiB，执行最长30秒，复用持久请求预算。客户端断开取消RPC，脏进程在下次使用前退出，迟到响应不能串给下一次调用。

自动化扩展当前是**显式调用、输出建议**，Core不会执行返回的任意命令，也没有无授权定时事件订阅。调用者应把明确选中的操作交给已有鉴权API；这些边界不能被capability声明绕过。

普通扩展可声明 `contract_probe_v1`，新模板默认启用。此时 `contract` 返回以下结构，`extensions` 与清单中的动作名称须一一对应。SDK 通过 `@plugin.extension("summarize")` 自动登记，已发布且未声明探测的扩展仍按原 v1 接口调用。

```json
{"version":1,"methods":["manifest","health","contract","extension_invoke"],"extensions":["summarize"]}
```

可安装的离线示例见 `examples/plugins/library-report`，不在builtins目录，不会自动启用。它实际使用library_summary_v1统计接口，没有外网依赖。后续音源可用统一配置保存目标地址／凭据，再按已声明合同提供能力；真实平台授权与权益须由插件实现和验证。

## NAS 与 WebUI 补充合同

扩展方法可提供不超过 500 字节的 `title` 与 `description`，WebUI 优先用于按钮和功能说明；稳定的 RPC `method` 不变。输出 schema 的字段 `description` 用于可读结果标签，原始 JSON 可折叠查看。配置修订冲突保留草稿并要求重新读取；敏感值不回填。

来源插件的 `resolve` 响应限制为 64 KiB；播放地址的内存缓存最多 256 项／8 MiB，过期项定期释放。不要把大型曲目清单或音频正文塞进播放地址响应。工作进程空闲五分钟可以被回收；登录与配置应持久化，不能只保存在进程全局变量。

[OpenAPI](../crates/core/src/openapi.rs) 包含播放列表交换的请求结构和权限。导入的 `request_id` 是账号范围内的幂等键，内容改变返回 409，已删除的导入结果返回 410；不执行导入文件里的网络地址或命令。

## 插件开发工具链

提供标准库 Python SDK、独立创建／检查／打包工具及 Core 设置中的开发工具入口；模板下载后自带 checker。Core 合同探测使用新的空数据目录，最多两个并行，最长25秒，不借用安装版登录状态；断开浏览器后仍完成有界清理。命令、发布与边界见 [插件开发指南](plugin-development.md)。

## 歌手专辑与独立发行目录（2026-10-27）

可选能力 `artist_albums_v1` 对应 RPC `artist_albums`：输入为已确认的 `track`、平台 `artist_id`、`page`、`refresh`。必须核对曲目身份与署名。返回 `source`、同一 `artist_id`、确认后的 `anchor`、`page`、`total`、`next_page` 及最多 30 项专辑。每项含 `source/release_id/title`，可附 `cover_url/release_date/track_count`。返回其他歌手或其他来源的数据会被拒绝；缺能力的插件继续展示已收录专辑。

可选能力 `album_catalog_v1` 对应 RPC `album_catalog`。输入 `release_id/page/refresh`，返回 `source/release_id/page/items/next_page`。每首曲目使用真实播放 ID，且其 `provider_data.release_id` 须与请求一致。打开已确认的专辑卡片时才拉取曲目，`remote=false` 仅读取已有资料。目录请求复用资料限流和分页缓存。

公开入口 `GET /library/catalog/artist/{id}/albums`，按 Core 歌手实体查询，支持 page/provider/refresh；返回 platforms 与 local 分页。专辑卡片使用 `release:{provider}:{release_id}` 进入现有独立专辑页面。同名不同发行、不同平台记录不会仅按标题合并。

### 可选目录排序 `catalog_order_v1`

声明此能力后，`artist_albums` 和 `related_catalog(kind=artist)` 接收 `sort`：`default`、`hot`、`release_new`、`release_old`。必须在完整目录的语义上排序再分页，不得仅对返回页排序。返回 `sorts` 可列出支持项；`hot` 是平台排序，不代表有可公开展示的热度数值。快照必须隔离不同排序；刷新仍遵守限流和同一实体身份。歌曲可在 `provider_data.release_date` 提供真实 ISO 日期，不得以抓取时间代替。旧插件保持默认目录顺序。


## 可选能力自检（API v1 增量）

音源声明 `contract_probe_v1` 后，安装／升级和管理员合同检查会在空数据目录调用 `contract`：返回 `{"version":1,"methods":["manifest","health","search",...]}`。Core 核对已声明能力对应的方法是否实际注册；未知扩展能力保留，旧 API v1 包未声明自检时沿用原流程。清单须控制在64个唯一能力、32个唯一音质ID之内。此自检只能证明方法与清单一致，不能替代真实账号、目录或播放验收。

搜索、目录、歌单和推荐中的曲目ID仍为 `<provider>:<stable-id>`，`source` 必须等于插件ID。能力缺失时客户端隐藏入口，不伪造热度、格式、图片或已确认的实体关系。Core 播放地址缓存按插件／账号会话修订隔离；地址过期复用有限刷新与冷却。下载必须明确返回 `download_allowed:true`，试听／受保护资源不作完整下载；新下载绑定同一会话修订，切换账号或升级后旧任务要求重新创建，不能继续拼接旧账号数据。已有完整下载不因此被删除。

独立场景检查与包验证见 [插件开发指南](plugin-development.md)，外出连接见[配置说明](remote-access.md)。

## 可选公开资料直连（2026-10-28）

插件可声明 `public_metadata_v1` 和允许的公开资料主机。`action=describe` 接收 `kind=artist|album,id=已确认的平台实体ID`，返回版本 1 的匿名 HTTPS 请求描述。`action=parse` 接收同一身份和 `response`，核验后输出标准资料字段。请求描述不含登录信息、Cookie、自定义认证头或账号数据。`related_catalog.skip_profile=true` 仅省略简介请求。客户端使用 Core 核验的公开请求描述和 HTTPS 地址。

Core 声明 `client_public_metadata_v1`。以下接口需要 `library` 权限；只读用户、旧 Core／插件和公开接口失败时客户端回退原 Core 路径：

- `GET /api/v1/library/catalog/{kind}/{id}/public-fetch?refresh=false`：从既有曲目关系确定实体 ID，返回匿名请求、插件修订、资料内容修订和 5 分钟有效期。同一插件修订 24 小时内回填过的资料返回 `fresh=true`。
- `POST` 同一路径：提交 `id,epoch,revision,expires_at,response`；最多1 MiB公开响应，校验当前身份／插件修订及并发资料变化，存入 `catalog_profiles.automatic`。人工字段不变，其他优先平台已有字段不覆盖；来源标记 `client_anonymous_response`，不把客户端输入当作新的身份匹配证据。
- `GET /api/v1/artwork/{id}/public-fetch`：返回 Core 已登记的公开图址、来源修订和 `cached` 状态。
- `PUT` 同一路径：二进制图片，最多20 MiB，头 `x-rmusic-source-revision` 必须与来源一致。复用 Core 图片校验／大图转换、内容去重及丢失恢复；返回 `cover_id,input_sha` 用于比对。有效缓存与本次内容相同时不上传；同URL内容更新时，携带 `x-rmusic-cached-content=描述时的cover_id` 做比较后替换，迟到旧版本拒绝；大图转换后保留原输入哈希，避免重复上传。客户端仅在缓存缺失或内容变化时回填；回填失败则回退 Core。此入口不接受客户端提供新 URL。

客户端设置默认关闭，仅影响本机的公开封面和歌手／专辑资料；歌词、曲目目录与音频仍由 Core 提供。Core 图片与资料缓存始终保留，不存在“启用直连后停止 Core 缓存”的分支。后续 Android 可使用同一 HTTP 合同，无 Swift 专属数据库结构或认证分支。

### 图片来源核验（可选 `artwork_probe_v1`）

QQ 插件 0.1.23 声明 `artwork_probe_v1`、`artwork_hosts:["y.gtimg.cn"]`。Core 仅在已登记图片返回失效状态后调用匿名 `artwork_probe({url})`；不声明此能力的旧插件继续使用原恢复路径。插件只识别自己的已知图址，使用图址中的精确平台实体 ID 查询，不以姓名搜索替换图片。

- 不识别图址：`{matched:false}`；请求失败或身份不一致不能当作“没有图片”。
- 已确认不存在：`{matched:true,source, url:原图址,kind:"artist"|"album",id:精确平台ID,name,image_status:"unavailable",image_url:null}`。
- 确认新图址：相同绑定字段加 `image_url:HTTPS地址`。Core 只接受该插件声明的图片主机，并核对原图址未变后更新来源。

QQ 的 `has_photo=0` 表示没有歌手头像；其 `pic.pic` 仍可能返回公共剪影。不能把该剪影保存为真人头像，也不能根据缺失字段／SDK 默认值断言无图。有头像时优先实际 `pic.pic`／图片 PMID，不假设其与歌手 MID 相同。

Core 对已确认无图的来源持久记录原因与歌手名，状态为 `unavailable`，不计入异常、暂停自动回源7天。手动刷新随时可重查；成功获取新图后撤销无图记录。图片读取及匿名直连描述返回 `404 artwork_not_provided`，而非网络失败；已有有效文件照常使用，手动图片与歌曲数据不变。该过程不删除缓存文件。

## 独立的平台推荐

Core 的个性化发现和队列电台由 Core 计算。平台栏目使用
`GET /api/v1/providers/{id}/recommendations?page=1`，调用已声明的
`recommendations` RPC。插件可按 `page` 返回 `next_page` 和 `sections`。
每个栏目提供稳定的 `id`、`title`、`kind`（`tracks`、`albums` 或
`playlists`），以及曲目 `items` 或 `playlists`。封面和曲目身份遵循
对应目录合同。Core 按声明的插件身份校验曲目和歌单，升级或换平台账号时
拒绝旧响应。旧插件仅返回 `items` 时，会显示为一栏平台精选。

外部账号需要该平台授权。插件额外声明 `public_recommendations_v1` 时，
Core 可通过独立匿名进程调用 `public_recommendations`。匿名栏目当前支持
曲目和专辑。账号型歌单通过家庭已连接的平台账号提供。
