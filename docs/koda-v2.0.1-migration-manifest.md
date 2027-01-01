# Koda V2.0.1 内部迁移清单

本清单记录阶段 11 第二批的内部标识迁移。运行时优先使用 Koda 标识，同时保留旧 OpenCode 路径的读取和清理回退。

| 项目 | V2.0.1 Koda 标识 | 旧标识 | 迁移策略 |
| --- | --- | --- | --- |
| 服务注册目录 | `<state>/koda/` | `<state>/opencode/` | 启动探测先读 `koda`，再读 `opencode`。本地 CLI 仍写旧目录时，桌面端镜像到新目录。 |
| 服务注册文件 | `service.json`、`service-local.json` | 同名文件 | 保留文件名以兼容 `koda-cli v2.6.x`，退出时清理 Koda 镜像。 |
| 桌面日志前缀 | `koda:`、`koda-storage:` | `opencode-rune:`、`opencode-storage:`、`opencode-desktop:` | 新日志使用 Koda 前缀，旧日志文件不重写。 |
| 配置目录 | 服务 `/api/config` 返回的全局文档 | `OPENCODE_CONFIG_DIR`、`%APPDATA%\opencode`、`%USERPROFILE%\.config\opencode`、`$HOME/.config/opencode` 中的 `opencode.json[c]` | 先读服务返回路径，再按代码中的显式候选清单回退。保存仍保留旧文件名，不删除旧配置。侧车 `koda-image-generation.json` 保持 Koda 名称。 |
| 发行环境变量 | `KODA_*` | `OPENCODE_RUNE_*` | Koda 变量优先，旧变量作为构建和运行兼容回退。 |
| 更新器环境变量 | `KODA_UPDATE_*`、`KODA_RELEASE_URL`、`KODA_ALLOW_HARNESS_UPDATES`、`KODA_SKIP_GATEKEEPER` | 对应的 `OPENCODE_RUNE_*` 变量 | 更新器使用 Koda 变量优先读取，旧变量继续支持本地脚本和旧安装。 |
| 更新缓存和诊断路径 | `%LOCALAPPDATA%\koda\Cache\Updates`、`%LOCALAPPDATA%\koda\Logs`、`<data>/koda/perf` | `%LOCALAPPDATA%\rune-opencode\Cache\Updates`、`%LOCALAPPDATA%\rune-opencode\Logs`、`<data>/rune-opencode/perf` | 新写入使用 Koda 路径。旧目录只作为迁移和读取输入，不自动删除或重命名。 |
| Windows setup 构建变量 | `KODA_SETUP_PAYLOAD`、`KODA_BUNDLE_CLI` | `OPENCODE_RUNE_SETUP_PAYLOAD`、`OPENCODE_RUNE_BUNDLE_CLI` | setup 优先使用 Koda 变量，旧变量仍可驱动旧发布脚本。嵌入内容和 CLI 包含策略不变。 |

验收要求如下。

- 已有 `opencode` 服务注册文件仍可被发现并接管。
- 新服务成功注册后会生成 Koda 目录镜像。
- 关闭 Koda 后旧服务和 Koda 镜像均不会留下活动服务进程。
- 日志新事件使用 Koda 前缀，协议字段和第三方提供商名称不改写。
- 旧 `opencode.json`、`opencode.jsonc`、凭据和作图侧车继续可读。
- 配置回退候选由 `features/settings/src/provider_persistence.rs` 的常量清单维护，不能通过未记录的路径静默扩展。
- 更新器变量的兼容读取集中在 `features/updater/src/feed.rs::env_compat`，新增变量不会绕过旧变量回退规则。
- 桌面目录和更新器文档已改为 Koda 主路径。`rune-opencode` 只保留在兼容说明中，避免把旧目录误当成新安装的写入目标。
- Windows setup 的 payload 和 CLI 打包开关已集中迁移到 Koda 变量，旧发布脚本仍可回退使用。

### 阶段 11 第三批更新器验收补充（2026-12-24）

- 更新器 Koda 环境变量已在 `features/updater/src/feed.rs::env_compat` 集中读取，`engine.rs`、`mac.rs` 和提示文本已同步使用 Koda 名称并保留 `OPENCODE_RUNE_*` 回退。
- `cargo check -p opencode-feature-updater --offline -j 1` 通过。桌面 debug 构建成功，版本启动输出 `koda 2.0.1 (local)`。
- 以 `KODA_UPDATE_INITIAL_DELAY_MS=1`、`OPENCODE_RUNE_UPDATE_INITIAL_DELAY_MS=999999` 启动，以及仅保留旧变量的启动均完成。两次均正常输出版本信息。

### 阶段 11 第四批路径文档迁移补充（2026-12-24）

- 新安装的更新缓存、日志和性能诊断路径统一记录为 Koda 路径。
- `rune-opencode` 仅作为旧路径兼容输入保留，迁移不会自动删除、重命名或改写旧目录。
- Windows 更新器安装根和暂存目录的说明已同步为 Koda 命名。crate/package/module 名称暂不改动，避免破坏仓库要求的 `opencode-feature-*` 依赖边界。
- `cargo check -p opencode-feature-updater --offline -j 1` 通过。该批为文档和迁移边界调整，没有新增运行时逻辑。

### 阶段 11 第五批服务发现验收补充（2026-12-24）

- Koda 服务注册路径优先级已在 `opencode-kit` 中固定为 Koda 路径，旧 `opencode` 路径继续读取。
- `KODA_BUILD_CHANNEL` 优先级已覆盖服务发现的稳定、Beta 和本地 profile 判断，旧构建变量继续回退。
- `cargo check -p opencode-kit --offline -j 1` 和带 Ghostty-VT 缓存的 `cargo check -p opencode-desktop --offline -j 1` 均通过。

### 已完成阶段集中验收补充（2026-12-24）

- 已核对 10A/10B 和 V2.0.1 发行物、版本输出、安装回执、配置文件和作图侧车。
- 已启动已安装 V2.0.1 桌面端，通过真实 `/api/provider`、`/api/model`、`/api/config` 验证第三方提供商、普通模型和图片模型可读。
- 已确认 Koda 与旧 OpenCode 服务注册镜像同时工作，正常关闭后进程和注册文件均清理。
- 本次验收不改变配置内容，不重新实现阶段 3、4 功能。

### 阶段 11 第六批安装器变量验收补充（2026-12-24）

- setup payload 支持 `KODA_SETUP_PAYLOAD` 主变量和 `OPENCODE_RUNE_SETUP_PAYLOAD` 回退。
- CLI 打包开关支持 `KODA_BUNDLE_CLI` 主变量和 `OPENCODE_RUNE_BUNDLE_CLI` 回退。
- PowerShell 语法检查、Koda payload 嵌入、旧 payload 回退和 `cargo check -p opencode-rune-setup --offline -j 1` 均通过。

补充证据：`build/artifacts-v2.0.1-batch6/Koda-2.0.1-windows-x64-setup.exe` 由 Koda 变量驱动的 package 脚本生成，SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`，Windows 元数据版本和产品名均为 Koda 2.0.1。

### 阶段 11 第七批发行开关验收补充（2026-12-24）

- `KODA_SYMBOLS`、`KODA_PGO_GENERATE`、`KODA_ONE_FILE`、`KODA_STALE_PROFILE_OK` 和 `KODA_BUNDLE_ASSETS` 已成为发行构建主变量，旧变量继续支持。
- `cargo check -p opencode-i18n --offline -j 1` 和带 Ghostty-VT 缓存的 `cargo check -p opencode-desktop --offline -j 1` 通过。
- `build/artifacts-v2.0.1-batch7/` 安装器生成成功，SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`。

### 阶段 11 第八批 macOS 构建变量验收补充（2026-12-24）

- macOS 构建脚本已支持 Koda 变量优先、旧 OpenCode Rune 变量回退，并将两组变量同步给下游脚本。
- Windows package 脚本在 Koda 开关组合下生成 setup 成功，SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`。
- 本批未执行 macOS 原生构建，原因是当前环境为 Windows。

### 阶段 11 阶段收口补充（2026-12-24）

阶段 11 的 Koda 变量、路径、服务发现、安装器和发行开关迁移已收口。`opencode-feature-*`、`opencode-desktop` 和 `opencode-kit` 等 crate/package 名称按架构约束保留，并作为显式迁移清单保留项。

最终状态为有条件通过：关键 crate、桌面构建、setup 生成和版本启动均通过。guardrails 因当前工作目录没有 `.git` 元数据无法运行，macOS 原生打包因当前平台不可用，均已登记为环境条件。

### 阶段 15 Git 基线复核补充（2026-12-24）

- OpenCode 1.0 的 Git 历史已迁移到 V2.0 工作区，并建立 `koda-v2.0-workspace` 本地 V2.0 基线分支。V1.0 `dev` 历史保留，不与当前 V2.0 文件树混用。
- guardrails 已恢复到可执行状态，8/11 项通过。剩余 arch-check、file-size 和 folder-shape 错误均来自当前 V2.0 设置模块的大文件和目录族结构，列为后续结构收口项。

### 阶段 16 结构收口复核补充（2026-12-24）

- 设置提供商、项目、worktree、任务、搜索和公共控件按职责拆分到子模块，保持既有服务和配置迁移边界不变。
- `pwsh scripts/guardrails.ps1` 已恢复为 11/11 通过。`arch-check` 报告 0 个 desktop/features/crates 文件超过 800 行硬上限，`folder-shape`、`cursor-allow` 和其他 guardrails 均通过。
- `cargo check -p opencode-feature-settings --offline -j 1` 和设置 Ghostty-VT 静态库缓存后的 `cargo check -p opencode-desktop --offline -j 1` 均通过。
- 本批不新增自动化测试，不重复实现阶段 3、4 的提供商或作图功能，图片编辑服务继续不作为发布阻塞项。

阶段 16 结构收口通过，V2.0.1 Windows 发布链路保持可构建。

### macOS 原生验收延期记录（2026-12-24）

macOS 原生构建和 `.app` 运行验收暂因当前 Windows 环境跳过，待 macOS runner 可用后单独执行。Windows V2.0.1 发布链路和 guardrails 结果保持通过。

### 阶段 17 Windows release 回归复核（2026-12-25）

阶段 16 最新源码已重新构建 Windows release 并完成解压启动/退出验收。最终包使用 `OPENCODE_CLI_VERSION=2.6.7` 固定 CLI 版本，桌面端为 `koda 2.0.1 (local)`，CLI 为 `opencode v2.6.7`。第一次 local 渠道打包得到 dev CLI 的问题已登记并修正，最终验收包为 `build/artifacts-stage17-release3/`。
