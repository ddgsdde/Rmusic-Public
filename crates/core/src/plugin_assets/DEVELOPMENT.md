# R-Music 插件 API v1

先在独立目录中开发、验证。插件以 Core 的系统用户身份运行，只安装可信代码。不要把账号、密钥、缓存和真实用户数据放到源码、测试用例或日志里。

## 普通扩展

在 manifest.json 的 extensions 中声明 method、标题、类别、授权范围、效果、上下文和输入输出结构。用 `@plugin.extension("summarize")` 注册同名函数，接收 inputs 和 context，直接返回与 output 匹配的对象。SDK 负责 extension_invoke 和版本封装。普通扩展只能使用已声明的上下文。读操作优先使用 read，写操作按 Core 允许的效果和权限声明。

## 音源插件

用 `@plugin.method("search")` 注册音源方法。source_methods.json 每行对应一个能力和一个必需的方法，同一能力可能对应多个方法。示例搜索返回空列表，发布前接入有授权的真实数据。曲目 source 必须是插件 ID，曲目 ID 使用插件 ID 和稳定的平台 ID 组合。登录、音质、封面与分页按平台实际能力声明。未验证的音质信息不要填零或标成无损。登录状态只存放在 RMUSIC_PROVIDER_DATA_DIR。

## 验收

保留 contract_probe_v1。SDK 会报告注册表。修改清单后请在模板目录执行以下命令。

```sh
python3 plugin_dev.py check .
python3 plugin_dev.py pack . --output ../plugin.zip
```

可以用 `python3 plugin_dev.py check . --scenarios ../cases.json` 验证独立用例。音源示例用例为 `[{"method":"search","params":{"query":"test","page":1},"expected":{"total":0}}]`。开发检查使用临时空数据目录。安装前由 Core 再检查版本兼容、权限和接口一致性。stdout 仅供 JSONL 请求应答使用。
