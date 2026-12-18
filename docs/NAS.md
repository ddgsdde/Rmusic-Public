# 在 NAS 安装 R-Music

适用 64 位 Linux NAS，支持 x86-64 和 ARM64。需要 Docker Engine、Compose v2、curl、sha256sum 和一个可读的音乐目录。Core、Web 和音源插件已装进镜像，无需在 NAS 上编译。

## 终端安装

在 NAS 的 SSH 终端使用有 Docker 权限的账号。请在独立的持久目录操作，首次安装前确认 TCP 7800 端口空闲。

```sh
mkdir -p rmusic && cd rmusic
curl -fL https://github.com/ddgsdde/Rmusic-Public/releases/latest/download/install.sh -o install.sh
sh install.sh
```

安装器自动判断处理器架构、校验镜像与 Compose 文件、导入镜像并等待服务响应。下载的是公开 Release，使用时无需登录容器仓库。

1. 已有音乐目录时，将本目录下 `.env` 中的 `RMUSIC_MUSIC=./music` 改成实际绝对路径，例如 `RMUSIC_MUSIC=/volume1/music`。也可以直接把文件放入自动创建的 `music` 文件夹。确认 NAS 允许容器用户 UID 10001 读取目录和文件。如需换端口，调整 `RMUSIC_PORT=7800`。修改后执行 `docker compose up -d`。
2. 浏览器打开 `http://NAS局域网地址:7800`，用实际地址和端口替换示例。在私人终端运行 `docker compose exec core cat /data/bootstrap.token`，复制一次性凭证，在网页创建管理员。凭证请勿贴到问题报告。
3. 在 Core 曲库设置新增目录 `/music`，启动扫描。这个目录以只读方式挂载，填写的是容器内路径。
4. 手机、Mac 或网桥与 NAS 接入同一局域网。找不到 Core 时，客户端可以手动输入浏览器中的地址。主机网络用于局域网发现，仅向可信网络开放服务。[外出访问](https://github.com/ddgsdde/Rmusic-Public/blob/main/docs/remote-access.md)需要另行配置，网桥留在局域网。

## 图形界面与离线导入

1. 在[同一版 Release](https://github.com/ddgsdde/Rmusic-Public/releases/latest) 下载 `rmusic-nas.zip`、`SHA256SUMS` 和对应镜像。Intel / AMD 选 `rmusic-core-linux-amd64.tar.gz`，ARM64 选 `rmusic-core-linux-arm64.tar.gz`。ZIP 只含部署文件。核对 SHA-256 后解压 ZIP。
2. NAS 容器管理器中使用「镜像 → 导入」载入镜像，确认名称为 `rmusic-core:public`。也可在终端执行 `docker load -i 镜像文件名`。
3. 打开 `compose.yaml`，将 `source` 的值改为已有音乐文件夹的绝对路径。通过「项目 → 新建」选择该文件并启动。保持主机网络和持久化卷。若界面不支持 Compose，请用上面的终端方式。
4. 在容器管理器里打开 core 的终端，执行 `cat /data/bootstrap.token`，然后按上面的步骤创建账号、扫描曲库。

## 启用在线音乐

- **QQ 音乐** 在管理员的插件页面找到 QQ 音乐，启用并扫码登录。可用内容和音质取决于账号。
- **Apple Music** 先按 [Wrapper v2](https://github.com/glomatico/wrapper-v2) 的说明在可信网络部署私有服务，准备有效订阅。在插件页面选择 Apple Music，填入 Wrapper 的私有地址，在安全连接下完成登录。使用主机网络且 Wrapper 在同一台 NAS 的 8080 端口时，可填 `http://127.0.0.1:8080`。不要将 Wrapper 暴露在公网。[详细配置](https://github.com/ddgsdde/Rmusic-Public/blob/main/docs/plugins/applemusic.md)
- **Home Assistant** 在「Core 设置 → 连接与访问」下载集成，按[安装指南](https://github.com/ddgsdde/Rmusic-Public/blob/main/docs/home-assistant.md)配置专用令牌。

## 升级、备份与故障排查

在更新前先备份数据库、配置和插件数据，另存 `.env` 与 `compose.yaml`。三个命名卷分别保存运行数据、音频缓存和备份。需要异机容灾时将备份复制到另一台设备。不要执行 `docker compose down -v`。

在原安装目录重新执行上面的 curl 和 sh 两行。脚本保留已有配置及数据卷，更新会短暂中断播放。已有插件目录不会被镜像覆盖，需要更新时在插件管理页导入该版的独立插件 ZIP。调整过 Compose 的用户可与 Release 中新版文件对照后合并。

网页打不开时先检查端口、NAS 防火墙和容器状态。曲库为空时检查音乐路径与读取权限。

```sh
docker compose ps
docker compose logs --tail 60 core
docker compose exec core ls -ld /music
```
