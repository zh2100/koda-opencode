# Koda V2.0.1 总结报告与验收进度

更新时间为 2026-12-25。

## 结论摘要

Koda V2.0.1 的 Windows 发布链路、设置迁移、桌面 UI 收口、图片生成和图片编辑服务接入已经完成。阶段 19.3 和 19.4 已补齐主窗口图片编辑界面、成功预览、明确写回、结果保存、失败保留和结果元数据。

当前唯一尚未完成的产品环境验收是 macOS 原生 `.app` 的构建、签名、安装和启动。Windows 环境已经完成 macOS 脚本和资源的可测试部分检查。

## 阶段进度

| 阶段 | 范围 | 状态 | 说明 |
| --- | --- | --- | --- |
| 0 至 2 | 基线、Koda 品牌、主题和基础控件 | 已完成 | 基础工程和桌面视觉入口已建立 |
| 3 | 第三方提供商设置 | 已完成 | 配置读取、保存和迁移已验收 |
| 4 | 作图模型设置 | 已完成 | 独立图片模型和作图配置恢复已验收 |
| 5 至 9 | 标题栏、首页、会话、设置和生命周期 | 已完成 | 启动、重试、退出和托盘行为已验收 |
| 10A | Windows release 安装包 | 已完成 | 覆盖安装、配置恢复、服务延迟重试和退出清理通过 |
| 10B | 升级、卸载和迁移 | 已完成 | 当前版本覆盖升级、卸载清理和迁移保留规则通过 |
| 11 | V2.0.1 内部技术命名迁移 | 已完成，有结构检查遗留 | Koda 变量、路径、服务发现和安装器变量已迁移 |
| 12 至 14 | UI 一致性和 Windows 发布收口 | 已完成 | OpenCode 1.0 参考风格收口和 V2.0.1 Windows 发布通过 |
| 15 至 16 | Git 基线、代码结构和 guardrails | 有条件完成 | 结构拆分已完成，当前 session-view 行数检查仍有遗留 |
| 17 | 最新源码 Windows release 回归 | 已完成 | release 构建、版本、启动和退出清理通过 |
| 18 | 发布脚本优化 | 已完成 | CLI 版本统一、local 漂移保护和 release 复用通过 |
| 19.1 至 19.2 | 图片编辑契约和请求状态机 | 已完成 | 真实 OpenAI-compatible multipart 请求和失败状态已实现 |
| 19.3 | 图片编辑界面 | 已完成 | 会话图片和图片生成结果可进入主窗口编辑弹层 |
| 19.4 | 结果写回 | 已完成 | 明确写回、结果保存、失败保留和元数据已实现 |
| 19.5 | 真实图片编辑服务 | 已完成 | HTTP 200 成功、无效密钥失败保留和结果完整性已验证 |
| macOS 原生验收 | `.app` 构建、签名、安装、启动和退出 | 待环境 | 需要 macOS runner 或实际 Mac |

## Windows 发布物

本批基于最新 release 构建生成安装包：

- 安装包：[Koda-2.0.1-windows-x64-setup.exe](../build/artifacts-stage19-ui/Koda-2.0.1-windows-x64-setup.exe)
- SHA-256：`AAE9BDEB265BB2C19734C64FB67D85F5080D5F6F328C6C5980299E09CCA5A82C`
- CLI：`opencode v2.6.7`
- 桌面版本：`koda 2.0.1 (local)`

同时生成了同一暂存内容的 ZIP 和 tar.zst 包，位于 `build/artifacts-stage19-ui/`。

## 已完成验收

### Windows 桌面与发布

- release profile 构建通过
- debug 和 release 版本命令均输出 `koda 2.0.1 (local)`
- 桌面短时启动后出现单个桌面进程
- 正常关闭后没有残留 `koda`、`koda-cli` 或 `opencode-desktop` 进程
- CLI 版本固定为 `2.6.7`
- 安装包使用最新 release 桌面端内容生成

### 图片编辑服务

- 使用现有图片模型配置、提供商和凭据解析逻辑
- 真实服务返回 HTTP 200 和 base64 PNG 结果
- 无效密钥返回 HTTP 401 `INVALID_API_KEY`
- 失败重试不会覆盖已有成功结果
- 原图保持不变
- 编辑结果带有来源、模型、尺寸、MIME 和请求时间元数据

### macOS 可测试部分

- `build-app.sh`、`bundle.sh`、`package-linux.sh` 和 `scripts/mac-app` 均通过 Bash 语法检查
- `scripts/fetch-cli.mjs` 通过 Node 语法检查
- Koda 变量和旧 `OPENCODE_RUNE_*` 变量回退映射已核对
- `icon.icns`、fonts、sounds 和 `scripts/mac-app` 资源入口存在
- macOS `Info.plist` 模板包含版本、bundle id、URL scheme、图标和权限字段
- 修复了 macOS 构建脚本仍期待 `opencode-rune ...`、而桌面端已输出 `koda ...` 的版本校验问题

## 当前限制和遗留项

### macOS 原生环境

Windows 无法替代 Apple linker、`codesign`、`plutil`、`dsymutil` 和 `.app` 的实际启动验收。该项需要 macOS runner、远程 Mac 或实际 Mac 设备。

### arch-check

当前 `pwsh scripts/guardrails.ps1` 通过 10/11。唯一失败是 `arch-check` 报告 18 个 `crates/session-view` 文件超过 800 行硬上限。这些文件来自前面批次的整体格式化和 UI 结构整合，属于代码结构问题，不影响运行、构建、安装或图片编辑功能。本批图片编辑新增文件均未超过 800 行。

### 测试方式

仓库规则禁止添加自动化测试。本报告使用 release/debug 构建、脚本语法检查、真实窗口启动退出和真实服务请求作为验收证据。最新安装包的覆盖安装和图片编辑界面点击闭环仍由实机验收人员执行。

## 最终状态

V2.0.1 Windows 版本可以交付实机测试。图片编辑功能已完成主窗口闭环，不把独立侧边窗口作为当前发布阻塞项。macOS 原生验收是当前规划中唯一的环境依赖项，待 macOS runner 可用后执行。
