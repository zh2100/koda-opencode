# Koda 配置完全隔离规划实施方案

## 一、目标

将 Koda 的配置、服务注册、凭据、模型目录、作图配置和图片运行数据完全归属于 Koda 自己的应用配置根目录。Koda 运行时不读取、不写入、不回退到 OpenCode 的用户配置目录。

本方案先完成路径和数据归属设计，再实施代码修改和安装包验证。源码隔离改动已经按本方案落地，用户配置迁移仍需通过明确的迁移入口完成。

完成后应满足以下结果：

- Koda 正式版和开发版使用不同的配置根目录
- Koda 启动的 CLI 只使用 Koda 配置根目录
- Koda 不读取 `%USERPROFILE%\\.config\\opencode`、`%APPDATA%\\opencode` 或其他 OpenCode 旧目录
- Koda 的提供商、模型、凭据和作图侧车文件在同一套 Koda 服务目录下管理
- OpenCode 的独立运行不受 Koda 配置影响
- 第三方提供商和作图模型不会因为 OpenCode 配置变化而消失或切换
- 旧 OpenCode 配置只通过一次性、明确的迁移流程导入，不能作为运行时回退
- 配置路径、配置来源和服务版本可以在诊断信息中确认，但 API KEY 不能显示

## 二、当前问题和证据

当前机器上同时存在以下配置来源：

| 配置来源 | 当前路径 | 现状 |
| --- | --- | --- |
| Koda 正式配置 | `%APPDATA%\\Koda\\service\\config` | 存在 `opencode.jsonc` 和 `koda-image-generation.json` |
| Koda 开发配置 | `%APPDATA%\\koda.debug\\service\\config` | 存在独立配置和作图侧车 |
| OpenCode 用户配置 | `%USERPROFILE%\\.config\\opencode` | 存在 `opencode.jsonc`、作图侧车和服务注册 |

正在运行的 Koda 服务注册属于 Koda 正式目录，但 `/api/config` 返回的文档路径指向 `%USERPROFILE%\\.config\\opencode\\opencode.jsonc`。这说明服务注册路径和有效配置文档路径没有统一。

当前代码中还有以下混用入口：

- `features/settings/src/provider_persistence.rs` 通过 `legacy_config_candidates()` 扫描 OpenCode 目录作为运行时后备路径
- `apps/desktop/src/workspace/lifecycle/image_generation.rs` 先扫描 Koda 数据目录，再尝试服务返回的配置文档
- `apps/desktop/src/workspace/servers/sidecar/shell_env.rs` 继承父进程环境，只设置部分 Koda 变量，没有明确覆盖 `OPENCODE_CONFIG_DIR`
- `crates/opencode-kit/src/local_service.rs` 在 Koda 服务找不到时仍会回退到 OpenCode 用户目录的服务注册
- 旧 `generate_image` 路径使用 `%TEMP%\\opencode\\images`，与 Koda 的图片能力没有统一归属

这些路径混用会造成以下现象：

- 设置页保存的模型和实际生图使用的模型不一致
- Koda 正式版、开发版和 OpenCode 的作图侧车互相覆盖或读取错误
- Koda 启动时误连接另一个 OpenCode 服务
- OpenCode 配置中的凭据或提供商出现在 Koda 页面
- 图片结果落入 OpenCode 临时目录，Koda 页面无法稳定读取

## 三、最终目录模型

### 3.1 Koda 配置根目录

配置根目录只能由 Koda 的统一 profile resolver 生成，业务代码不能自行拼接目录。

| 构建渠道 | Koda 根目录 | 服务配置目录 | 服务状态目录 |
| --- | --- | --- | --- |
| Release | `%APPDATA%\\Koda` | `%APPDATA%\\Koda\\service\\config` | `%APPDATA%\\Koda\\service\\state` |
| Debug | `%APPDATA%\\koda.debug` | `%APPDATA%\\koda.debug\\service\\config` | `%APPDATA%\\koda.debug\\service\\state` |
| Stable | `%APPDATA%\\koda.stable` | `%APPDATA%\\koda.stable\\service\\config` | `%APPDATA%\\koda.stable\\service\\state` |
| Beta | `%APPDATA%\\koda.beta` | `%APPDATA%\\koda.beta\\service\\config` | `%APPDATA%\\koda.beta\\service\\state` |

实际渠道名称以构建配置和安装器的 profile resolver 为准。开发版不能读取 Release 目录，Release 也不能读取 Debug 目录。

### 3.2 Koda 目录内的数据归属

- 全局配置文档放在 Koda 服务配置目录
- `koda-image-generation.json` 与全局配置文档放在同一目录
- 服务注册、锁文件和状态文件放在 Koda 服务状态目录
- 凭据由 Koda 启动的 CLI 使用 Koda 配置根目录管理
- Koda 应用数据库、设置和会话索引使用 Koda 自己的应用目录
- 图片临时文件和媒体缓存通过 Koda profile resolver 生成，禁止使用 `opencode` 固定目录名
- 任何用户可见路径都必须来自统一 resolver，不能读取环境变量后直接拼接旧 OpenCode 目录

## 四、运行时隔离规则

### 4.1 服务启动环境

Koda 启动 `koda-cli serve --service` 时必须显式设置：

- `OPENCODE_CONFIG_DIR` 指向 Koda 服务配置目录
- `KODA_SERVICE_ROOT` 指向 Koda 服务目录
- `XDG_STATE_HOME` 指向 Koda 服务状态目录
- Koda 的服务注册文件使用 Koda profile 专属路径

启动前必须清理可能来自父进程的冲突变量，包括 `OPENCODE_CONFIG_DIR`、`OPENCODE_CONFIG_CONTENT`、`OPENCODE_SERVER_URL`、`OPENCODE_SERVER_PASSWORD`、`XDG_CONFIG_HOME` 和旧的 Koda 根目录变量。清理后再写入当前 Koda profile 的值。

`OPENCODE_CONFIG_CONTENT` 只能承载 Koda 明确需要的服务覆盖项，不能让它隐式指向用户 OpenCode 配置。服务启动日志中只记录 profile 名称和路径是否匹配，不记录凭据内容。

### 4.2 服务发现

Koda 的本地服务发现顺序只能是：

1. 当前 Koda profile 的显式服务注册
2. 当前 Koda profile 的备用注册文件
3. 明确传入的远程服务地址

Koda 不再回退到以下服务注册：

- `%USERPROFILE%\\.config\\opencode\\service.json`
- `%USERPROFILE%\\.local\\state\\opencode\\service.json`
- `%APPDATA%\\opencode\\service.json`

只有用户在服务器设置中明确添加远程服务时，才允许连接非 Koda profile 的服务。

### 4.3 配置文档校验

所有本地配置读写必须通过统一的 `KodaConfigRoot` 校验：

- 路径必须位于当前 Koda profile 的服务配置目录
- 文件名只能是 `opencode.json` 或 `opencode.jsonc`
- 侧车文件只能是 `koda-image-generation.json`
- 路径不匹配时直接报出配置来源错误，不再尝试其他目录
- `/api/config` 返回的文档路径必须与当前 Koda profile 一致
- 路径不一致时服务标记为配置隔离失败，设置页保留编辑内容但不显示保存成功

## 五、提供商、凭据和模型目录边界

### 5.1 提供商配置

第三方提供商只写入当前 Koda profile 的配置文档。`features/settings` 不再把 OpenCode 目录列入运行时后备候选。

保存成功必须同时验证：

- `/api/config` 的文档路径属于当前 Koda profile
- provider ID 出现在 Koda 服务目录
- 勾选模型出现在 Koda 模型目录或 Koda 的兼容模型投影
- 当前会话模型选择器收到同一份 Koda 模型目录
- OpenCode 用户配置文件内容没有变化

### 5.2 凭据

- API KEY 只能交给当前 Koda 服务的凭据接口保存
- Koda 不读取 OpenCode 的凭据库作为后备
- Koda 不把 API KEY 写入 `opencode.jsonc`、侧车、日志、错误正文或迁移报告
- 凭据验证失败时只报告当前 Koda 提供商凭据无效，不报告密钥内容
- 如果旧凭据存储无法安全迁移，迁移向导要求用户在 Koda 中重新输入，不复制明文密钥

### 5.3 模型目录

模型目录必须绑定当前 Koda 服务实例和当前 profile。禁止使用另一个 OpenCode 服务的目录缓存填充 Koda 页面。

## 六、作图配置和图片路径边界

### 6.1 作图配置

作图配置的唯一持久化位置是当前 Koda 服务配置目录中的 `koda-image-generation.json`。全局 `image_generation` 字段只能作为兼容写入，不作为唯一来源。

读取顺序固定为：

1. 当前 Koda profile 的 `koda-image-generation.json`
2. 当前 Koda profile 的全局配置文档中的 `image_generation`
3. 没有配置时返回未配置状态

禁止读取：

- `%USERPROFILE%\\.config\\opencode\\koda-image-generation.json`
- `%APPDATA%\\opencode\\koda-image-generation.json`
- `%APPDATA%\\koda.debug`（Release 运行时）

### 6.2 生图调用

生图调用必须使用同一份 Koda profile 上的：

- 作图模型
- provider ID
- base URL
- Koda 服务凭据
- 图片 API 协议

调用前校验配置来源和 provider 来源属于同一个 Koda profile。来源不一致时停止调用，并显示配置隔离错误，不尝试 OpenCode provider 或旧模型。

### 6.3 图片结果

图片结果必须通过 Koda 的媒体或会话附件链路回写。旧 `generate_image` 产生的 `%TEMP%\\opencode\\images` 路径不能作为 Koda 的默认结果路径。

如果底层协议必须使用临时文件，临时目录也必须由 Koda profile resolver 生成，并在会话引用创建成功后执行清理策略。会话中保存的是 Koda 媒体引用或可靠的内嵌数据，不保存 OpenCode 临时绝对路径。

## 七、旧配置迁移策略

### 7.1 运行时规则

迁移完成后，Koda 运行时永远不扫描 OpenCode 目录。旧目录只作为迁移输入，不能作为读取失败时的后备来源。

### 7.2 触发条件

只有以下情况允许触发迁移：

- 用户在首次启动向导中明确选择导入
- 用户在设置中明确点击“导入旧 OpenCode 配置”
- 已有 Koda 迁移标记显示本次升级尚未完成，且用户确认继续

静默启动不能自动合并 OpenCode 配置。

### 7.3 导入内容

- 提供商名称、URL 和模型声明可以导入到 Koda 配置
- 模型可见性按 Koda 规则重新确认
- API KEY 不从旧文件复制到 Koda 文件
- 旧凭据只有在服务提供安全迁移接口时才迁移，否则要求重新输入
- 作图模型只导入到 Koda 侧车，并要求重新确认图片 API
- 迁移前创建 Koda 侧备份，OpenCode 原文件保持不变

### 7.4 迁移标记

迁移完成后写入 Koda profile 专属的迁移记录，至少包含：

- 来源目录的规范化路径
- 导入的 provider ID 列表
- 是否需要重新输入凭据
- 作图配置是否导入
- 时间和 Koda 版本

记录不得包含 API KEY。

## 八、实施阶段和验收边界

### 阶段 0  路径审计和基线冻结

工作内容：

- 列出 Koda、Debug 和 OpenCode 的实际路径
- 记录运行中的 CLI 命令行、服务注册和 `/api/config` 返回路径
- 记录提供商、模型、侧车和凭据接口的归属
- 不修改任何文件

验收边界：输出路径矩阵和证据，确认当前混用点。

### 阶段 1  统一 profile resolver

工作内容：

- 建立 Release、Debug、Stable、Beta 的 Koda profile resolver
- 统一应用数据、服务配置、服务状态、缓存和图片临时目录
- 删除业务代码中的旧目录拼接

验收边界：同一构建运行只能得到一个 Koda profile 根目录，Debug 和 Release 互不读写。

### 阶段 2  服务环境和服务发现隔离

工作内容：

- 为 CLI 设置显式 `OPENCODE_CONFIG_DIR`
- 清理继承的 OpenCode 环境变量
- 限制本地服务发现到 Koda profile
- 对 `/api/config` 返回路径做归属校验

验收边界：启动后 `/api/config` 的文档路径必须属于当前 Koda profile，服务注册和配置目录一致。

### 阶段 3  提供商和凭据隔离

工作内容：

- 提供商持久化只写 Koda 配置文档
- 凭据只使用当前 Koda 服务凭据存储
- 模型目录、可见性和会话模型选择器只使用当前 Koda 服务

验收边界：在 OpenCode 配置中预置不同 provider 后启动 Koda，Koda 不显示它们。Koda 添加 provider 后退出 Koda，OpenCode 配置不发生变化。

### 阶段 4  作图配置和结果路径隔离

工作内容：

- 作图侧车固定在当前 Koda profile
- 生图调用校验 provider、凭据和模型来源一致
- 图片结果使用 Koda 媒体或会话附件链路
- 禁止旧 `generate_image` 路径成为 Koda 默认路径

验收边界：修改 Koda 作图模型不会改变 OpenCode 配置，Koda 生图使用页面选择的模型，结果在 Koda 会话中可读。

### 阶段 5  一次性迁移

工作内容：

- 增加明确的导入入口和迁移确认
- 导入 provider、模型和作图配置
- 凭据按安全能力迁移或要求重新输入
- 写入迁移标记和备份

验收边界：迁移后关闭导入入口，Koda 后续启动不再读取 OpenCode 目录。

### 阶段 6  安装包和恢复验收

工作内容：

- Release 覆盖安装
- Debug 与 Release 并存运行
- 冷启动、服务延迟、退出和升级恢复
- 验证配置路径和版本渠道一致

验收边界：安装包、桌面端、CLI、服务注册和配置根目录全部属于同一 Koda profile。

## 九、手工验收矩阵

仓库规则要求通过构建、运行和手工验收验证，不新增自动化测试。

### 隔离验收

- OpenCode 配置存在 provider A，Koda 首次启动不显示 provider A
- Koda 添加 provider B，OpenCode 配置文件哈希不变
- Koda 保存作图模型 C，OpenCode 作图配置不变
- Koda 重启后仍使用 Koda 的 provider B 和模型 C
- Debug Koda 修改配置不会改变 Release Koda
- Release Koda 修改配置不会改变 Debug Koda
- Koda 的 `/api/config` 路径属于当前 Koda profile
- 服务重启后不会连接 `%USERPROFILE%\\.config\\opencode\\service.json`

### 生图验收

- 设置页显示的作图模型与实际请求模型一致
- provider、凭据、作图模型的 profile 来源一致
- 生图成功后图片能在当前 Koda 会话显示
- 失败提示显示具体配置来源或上游状态，不显示模糊的路径错误
- 图片结果不依赖 `%TEMP%\\opencode\\images` 的旧路径
- 图片模型不会出现在普通会话模型选择器

### 迁移验收

- 用户确认后才读取旧 OpenCode 配置
- OpenCode 原配置不被修改
- API KEY 不写入迁移文件和日志
- 迁移完成后断开旧目录，删除或改名旧配置不会影响 Koda
- 迁移失败可回滚 Koda 新增文件，不破坏 OpenCode 原配置

### 发行验收

- Release 安装包使用 `Koda` 目录
- Debug 构建使用 `koda.debug` 目录
- 桌面进程和 CLI 进程使用同一 profile
- 覆盖安装后 provider、模型、作图侧车和会话索引恢复
- 卸载和重新安装行为符合迁移清单

## 十、风险和回滚

### 风险

- 旧版本配置未导入导致用户看不到原 provider
- CLI 仍受父进程环境变量影响
- `/api/config` 返回路径与启动环境不一致
- 凭据存储无法跨 profile 迁移
- Debug 和 Release 误共用服务端口或注册文件
- 图片结果仍由旧 OpenCode 工具写入临时目录

### 回滚

- 配置写入前保留 Koda 备份
- 迁移只新增 Koda 文件，不覆盖 OpenCode 原文件
- 服务环境改动失败时停止启动并显示配置隔离错误
- 保留上一版安装包和 Koda profile 备份
- 回滚不能重新启用 OpenCode 目录作为静默运行时后备

## 十一、完成判定

同时满足以下条件后，配置隔离才算完成：

- Koda Release、Debug 和其他渠道各自使用独立 profile
- Koda 服务配置路径、服务注册路径和 `/api/config` 返回路径一致
- Koda 运行时不扫描 OpenCode 配置和服务注册目录
- 提供商、模型、凭据和作图侧车只归当前 Koda profile
- 作图模型和生图请求使用同一份 Koda 配置来源
- 图片结果不依赖 OpenCode 临时路径
- OpenCode 原配置和运行状态不受 Koda 修改影响
- 旧配置只通过明确迁移导入，迁移后不再运行时读取
- 正式包覆盖安装、冷启动、重启恢复和退出清理均有手工证据

## 十二、当前实施进度

截至本次实施，配置隔离相关代码状态如下：

- 统一 Koda profile resolver 已完成，Release、Debug、Stable 和 Beta 使用独立根目录规则
- CLI 启动环境隔离已完成，启动前清理继承的 OpenCode 和旧 Koda 环境变量，再写入当前 profile 的服务配置和状态目录
- 本地服务发现已完成收敛，已移除 OpenCode 用户目录、XDG OpenCode 状态目录和 `OPENCODE_CONFIG_DIR` 注册文件的运行时回退
- 提供商配置路径校验已完成，保存只允许当前 Koda profile 的 `opencode.json` 或 `opencode.jsonc`
- 作图配置路径校验已完成，侧车只读取当前 profile 的 `koda-image-generation.json`，非本地服务不能读写本地作图配置
- 已兼容 CLI 2.6.x `/api/config` 不返回文档 `path` 的情况。缺少路径时只使用当前 profile resolver 的目录，明确返回外部路径时仍会拒绝
- `opencode-kit`、`opencode-feature-settings` 和 `opencode-desktop` 的离线编译检查已通过
- 已完成一次临时 profile 的手工服务探针，验证 `/api/config` 在隔离环境下可启动且不读取用户 OpenCode 目录，探针进程已停止
- 尝试构建 Release 安装包时被工作区已有的会话节点导航编译错误阻断。该错误位于节点导航改动范围内，本次按要求没有修改该部分

以下工作仍未完成，不能视为整份方案的最终验收：

- 一次性“导入旧 OpenCode 配置”界面和迁移记录尚未实施
- Release 安装包的覆盖安装、冷启动、真实重启恢复和 Debug/Release 并存验收尚未完成。当前包构建需先由节点导航调整修复其自身的编译错误
- 真实第三方 provider、凭据和生图链路需要在新的 Release 包中重新手工验收

## 十三、当前决策

- 本次实施只修改 Koda 配置隔离相关代码，不修改会话节点导航代码，也不修改用户 OpenCode 配置
- 不把截图中的 `Upstream request failed` 直接判定为生图接口失败
- 先解决 Koda 与 OpenCode 的配置归属，再重新测试第三方提供商和真实生图
- 不自动复制 API KEY，凭据迁移必须使用安全接口或要求用户重新输入
- 不新增自动化测试，按仓库规则使用构建、运行和手工验收
