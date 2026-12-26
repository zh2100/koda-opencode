# Koda 配对、手机端和服务器部署修改规划

## 文档状态

当前文档只记录修改规划，不包含实现代码。桌面端和手机端尚未按本方案修改。

本方案以 Koda 保持现有 OpenCode 配对协议兼容为前提。用户可见的名称、CLI 命令和应用标识改为 Koda，接口路径和认证格式暂时保持兼容，以减少桌面端、Web 端和手机端的联动改动。

## 1. 目标和范围

目标包括以下内容。

- Koda 桌面端能够正确启动 `koda-cli` 的后台服务
- 设置中的配对页面能够生成二维码和配对链接
- Android 和 iOS 手机端能够扫描二维码并连接 Koda 服务
- `koda-cli` 可以部署在独立服务器上，执行会话、构建、测试和图片相关任务
- 后台通知可以使用 Koda 自己部署的中继服务

本方案不把手机工程合并进当前桌面仓库。手机端继续使用独立仓库，并通过 HTTP API、事件流和配对协议连接 Koda 服务。

## 2. 当前源码检查结论

### 2.1 桌面端已有配对协议

当前代码已经包含以下配对流程。

1. 桌面端向本机服务发送 `POST /api/pair`
2. 服务返回一次性配对码
3. 桌面端生成 `{"code","urls"}` 格式的二维码内容
4. 配对链接使用 `/auth/connect/<code>`
5. 手机端访问配对链接并获得 `{ "token": "..." }`
6. 手机端使用 token 访问会话和事件接口

相关文件包括以下内容。

| 文件 | 作用 |
| --- | --- |
| `plugins/pairing/init.js` | 配对页面、二维码、链接和远程地址处理 |
| `plugins/pairing/machine.js` | 配对流程状态转换和超时重试 |
| `plugins/pairing/service.js` | 远程访问开关和服务启动流程 |
| `plugins/pairing/app.js` | 调用本机 CLI 和保持屏幕唤醒 |
| `apps/desktop/src/workspace/servers/pairing.rs` | 配对链接解析和 token 兑换 |
| `apps/desktop/src/plugin_host/services/net.rs` | `POST /api/pair` 的插件网络调用 |
| `crates/opencode-runtime/src/pairing.rs` | 配对地址和链接解析 |
| `crates/opencode-kit/src/pairing.rs` | 配对链接兑换和错误处理 |

### 2.2 发现的 Koda 改名缺口

当前桌面侧车已经使用 `koda-cli`，但配对插件仍有 OpenCode CLI 调用。

- `plugins/pairing/app.js` 仍使用 `program: "opencode"`
- `apps/desktop/src/plugin_host/services/process.rs` 只识别 `opencode` 和 `opencode.exe`
- `plugins/pairing/service.js`、`plugins/pairing/machine.js` 和 `plugins/pairing/init.js` 仍显示 `opencode service` 或 `opencode pair`
- 配对插件语言文件仍包含 OpenCode 品牌文案
- `crates/opencode-kit/src/pairing.rs` 的错误文本仍提示 `opencode pair`
- i18n 文件中已经出现 Koda 和 OpenCode 混用的文本

这部分是桌面配对需要优先处理的实际问题。当前 `apps/desktop/src/workspace/servers/sidecar/` 和安装器已经围绕 `koda-cli` 工作，因此配对插件和进程解析器需要与侧车实现对齐。

## 3. 协议兼容边界

第一版建议只改品牌和 CLI 名称，保留以下线上的协议值。

| 项目 | 第一版处理 |
| --- | --- |
| `POST /api/pair` | 保持不变 |
| `GET /auth/connect/<code>` | 保持不变 |
| 二维码 JSON 字段 `code` 和 `urls` | 保持不变 |
| 兑换结果字段 `token` | 保持不变 |
| 会话、项目、消息和事件 API | 保持现有兼容格式 |
| Basic Auth 用户名 `opencode` | 暂时保持为协议兼容值 |
| 页面显示名称 | 改为 Koda |
| CLI 命令 | 改为 `koda-cli` |
| 手机应用深链接 | 后续改为 Koda 的 scheme |

Basic Auth 用户名是否改为 `koda` 需要单独立项。若修改，桌面端、服务器、Web 端、Android 和 iOS 必须同步变更。第一版保留 `opencode` 可以避免破坏已有客户端和旧配置。

## 4. 桌面端修改规划

### 阶段一 统一 CLI 启动

目标是让设置中的配对页面能够启动安装包内的 Koda CLI。

需要修改以下文件。

#### `plugins/pairing/app.js`

- 将配对服务进程从 `opencode` 改为 `koda-cli`
- 保留 `service get remote`
- 保留 `service set remote true/false`
- 保留 `service start`
- 更新日志和错误提示中的产品名称

#### `apps/desktop/src/plugin_host/services/process.rs`

- 识别 `koda-cli`
- Windows 下识别 `koda-cli.exe`
- 继续调用 `servers::sidecar::resolve_cli_command()` 获取捆绑 CLI
- 过渡期可以同时接受 `opencode` 和 `opencode.exe`，用于兼容旧插件和旧安装包

#### `plugins/pairing/service.js`

- 更新命令说明和错误日志
- 保留远程访问开关的状态机和超时策略
- 不改变远程服务状态字段，避免破坏已有配置

### 阶段二 统一配对界面和文案

需要修改以下文件。

- `plugins/pairing/init.js`
- `plugins/pairing/machine.js`
- `plugins/pairing/locales/*.json`
- `plugins/pairing/plugin.toml`
- `crates/opencode-kit/src/pairing.rs`
- `crates/opencode-i18n/locales/official/*.json`
- `crates/opencode-i18n/locales/fill/*.json`

需要统一的内容包括以下项目。

- OpenCode server 改为 Koda server
- OpenCode app 改为 Koda app
- `opencode pair --remote` 改为 `koda-cli pair --remote`
- `opencode service get password` 改为 `koda-cli service get password`
- OpenCode pairing code 改为 Koda pairing code

二维码内容不做品牌字段扩展，仍使用现有 `{"code","urls"}` 结构。手机端已经能够识别这个结构，扩展字段会增加联调成本。

### 阶段三 检查远程地址和隧道

需要确认以下行为。

- 远程访问开启后，服务状态能够返回手机可访问的 HTTPS 地址
- 配对页面优先选择远程 HTTPS 地址
- 自定义 HTTPS 地址可以保存并用于配对
- 隧道启动超时后可以重试
- 关闭远程访问后，旧连接按照预期失效
- 局域网地址、Tailscale 地址和公网域名都可以作为配对地址

域名不是协议硬性要求。公网部署建议使用 HTTPS 域名或 Tailscale 地址，避免直接暴露明文 HTTP 端口。

## 5. 服务器部署规划

### 5.1 运行方式

`koda-cli` 可以作为无界面的服务进程运行。服务器负责模型调用、文件操作、Shell 命令、构建、测试和图片任务，桌面端或手机端只负责连接和操作。

当前桌面端使用的服务形式类似以下命令。

```powershell
koda-cli serve --service --hostname 0.0.0.0 --port 4096
```

正式部署时应使用 systemd、Windows 服务、Docker 或其他进程管理器保持进程运行。服务器需要准备以下内容。

- Koda CLI 和与桌面端匹配的版本
- 项目目录和文件权限
- 模型提供商 API Key
- 运行构建和测试所需的工具链
- 服务器防火墙和反向代理配置
- HTTPS 或可靠的内网访问方式

### 5.2 网络入口

可以使用以下连接方式。

- 局域网 IP 和端口
- Tailscale 或其他私有网络地址
- Caddy 或 Nginx 反向代理后的 HTTPS 域名
- Koda 远程隧道地址

如果手机需要从公网访问，建议使用 HTTPS 反向代理或远程隧道。直接把服务端口暴露到公网需要额外的访问控制和防火墙规则。

### 5.3 服务器安全

Koda 会在服务器上执行项目命令，因此正式部署需要进行隔离。

- 使用专用系统用户运行 Koda
- 限制可访问的项目目录
- 不使用管理员或 root 账户运行任务
- 将 API Key 放在服务器环境变量或安全凭据存储中
- 通过防火墙限制服务端口
- 对公网入口启用 HTTPS
- 对高风险构建使用容器或虚拟机隔离
- 保留服务日志，但避免记录配对码、token 和模型密钥

## 6. 手机端修改规划

手机端使用独立项目 [anomalyco/opencode-mobile](https://github.com/anomalyco/opencode-mobile)。它包含 Android、iOS 和通知中继源码，不会自动随 Koda 桌面端构建。

需要在独立分支或独立仓库中处理以下内容。

### 应用品牌

- 应用名称改为 Koda
- Android 包名改为 Koda 的包名
- iOS Bundle ID 改为 Koda 的 Bundle ID
- 图标、启动图和商店元数据改为 Koda
- 删除或替换 OpenCode 品牌文案

### 配对入口

- 保留二维码解析 `{"code","urls"}`
- 保留 `/auth/connect/<code>` 兑换流程
- 将 `opencode://pair` 和 `opencode-ios://pair` 改为 Koda 的 scheme
- 将 `opencode pair --remote` 改为 `koda-cli pair --remote`
- 保留手动输入服务器地址和密码的备用入口

### 通知中继

手机项目当前配置了 OpenCode 官方通知中继地址。Koda 正式发布时需要部署自己的中继 Worker，并把手机端的 `NOTIFY_RELAY_URL` 改为 Koda 地址。

中继源码位于手机项目的 `relay/` 目录。部署时需要配置 Cloudflare Worker、APNs 凭据，以及可选的 Firebase FCM 凭据。中继只负责后台推送，前台会话和配对不经过中继。

## 7. 实施顺序

### P0 协议冻结

- 确认第一版保留 `/api/pair` 和 `/auth/connect/<code>`
- 确认是否暂时保留 Basic Auth 用户名 `opencode`
- 确认 Koda CLI 的正式命令名为 `koda-cli`

### P1 桌面 CLI 对齐

- 修改配对插件调用 `koda-cli`
- 修改进程解析器识别 `koda-cli`
- 保留旧的 `opencode` 兼容别名
- 构建桌面端并确认配对页面不再寻找错误的 CLI

### P2 桌面文案和配对页面

- 统一配对页面文案
- 统一 CLI 命令提示
- 清理 i18n 中 Koda 和 OpenCode 混用内容
- 保留二维码和链接协议

### P3 服务器部署验证

- 在独立服务器启动 `koda-cli serve`
- 通过局域网或 HTTPS 地址访问
- 验证会话、构建、测试和图片任务
- 验证 API Key 和项目权限
- 验证服务重启后的状态恢复

### P4 手机端联调

- 使用 Android 或 iOS 手机端扫码
- 验证 token 兑换
- 验证会话列表、消息、事件和文件相关操作
- 验证失效配对码、重复配对码和不可达地址

### P5 通知中继

- 部署 Koda 自己的 Worker
- 配置 APNs
- 视 Android 发布需求配置 FCM
- 修改手机端中继地址
- 验证前台连接和后台推送

## 8. 验收清单

仓库规则不新增或运行自动化测试，本项目采用构建、安装和实际联机检查。

### 桌面端

- 安装包包含 `koda-cli.exe`
- 配对页面能够启动 Koda CLI
- 远程访问开关可以打开和关闭
- 二维码可以生成并在过期后刷新
- 配对链接可以复制
- CLI 不再依赖开发目录中的 `opencode.exe`
- 旧版安装包不会因为缺少兼容别名而无法启动

### 服务器

- `koda-cli serve` 能持续运行
- 手机可以访问服务地址
- 服务端执行的项目路径正确
- 构建和测试命令在服务器环境中可用
- 模型 API Key 只存在于服务器
- 服务器重启后可以恢复服务

### 手机端

- Android 能扫描 Koda 二维码
- iOS 能扫描 Koda 二维码
- 手机可以兑换一次性 token
- 会话、消息和实时事件能够正常工作
- 手动输入服务器地址可以作为备用方案
- 后台通知使用 Koda 自己的中继地址

## 9. 风险和回滚策略

### CLI 名称不一致

这是当前最直接的风险。桌面侧车已经使用 `koda-cli`，配对插件仍调用 `opencode`。修改进程解析器时应保留旧名称识别，便于旧安装包回滚。

### 协议值被误改

不要仅因为品牌改名而修改 `/api/pair`、`/auth/connect`、`token` 或 Basic Auth 用户名。协议值一旦变化，手机端和旧客户端必须同步升级。

### 远程地址不可达

二维码生成成功不代表手机一定可以连接。必须检查地址的网络可达性、DNS、HTTPS 证书、防火墙和反向代理路径。

### 服务器权限过大

Koda 会执行服务器上的命令。生产部署需要使用专用账户、受限工作目录和容器隔离，避免将服务器管理员权限交给会话工具。

## 10. 完成标准

满足以下条件后，才认为 Koda 桌面配对和手机端联调完成。

1. Koda 桌面端配对页面调用的是 `koda-cli`
2. 安装包中的 CLI、桌面端和服务协议版本一致
3. 手机可以扫描二维码并兑换 token
4. 手机能够加载会话并提交任务
5. 独立服务器能够运行 Koda 服务并完成构建和测试
6. 公网访问使用 HTTPS 或可靠的私有网络
7. 后台通知不再依赖 OpenCode 官方中继
8. 旧版 OpenCode 协议客户端在兼容范围内仍能连接

