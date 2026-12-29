<p align="center">
  <img src="apps/desktop/assets/icon/koda-brand-icon.png" width="88" alt="Koda 标志">
</p>

<h1 align="center">Koda</h1>

<p align="center"><strong>把 AI 对话、代码审查、终端和文档预览放在同一个项目工作区。</strong></p>

<p align="center">
  <a href="#快速上手">快速上手</a> ·
  <a href="#核心功能">核心功能</a> ·
  <a href="#长会话导航与用量提醒">长会话导航与用量提醒</a> ·
  <a href="#性能与可靠性">性能与可靠性</a> ·
  <a href="docs/koda-build.md">构建指南</a>
</p>

Koda 是基于 [OpenCode](https://github.com/anomalyco/opencode) 和 [Rune](https://github.com/anomalyco/rune) 开发的原生 AI 编程工作区。你可以打开本地项目，让智能体追踪一段代码、解释错误、修改文件，再逐项查看它运行了哪些命令、改动了哪些行，以及结果在浏览器里是什么样子。

**Koda 2.0.1** 重点改善了长会话回看、多模型切换和 Windows 安装体验。桌面端使用 Rust 与 Rune 绘制界面，配套的 CLI 服务管理会话和工具。Windows Release 安装包同时携带浏览器与 Office 预览引擎，方便在受限网络下查看本地内容。在线模型、外部网页和部分可选资源仍需要网络。

<picture>
  <source srcset="docs/assets/app-hero-dark.png" media="(prefers-color-scheme: dark)">
  <img src="docs/assets/app-hero-light.png" alt="工作区示例：在会话旁查看流程图和代码差异" width="100%">
</picture>

## 快速上手

### 安装与连接模型

1. **安装桌面端。** 已有 Windows x64 安装包时，运行 `Koda-2.0.1-windows-x64-setup.exe`，阅读[软件使用声明](apps/installer/assets/notice.zh-CN.txt)，按向导完成当前用户安装。升级前保存工作、退出 Koda，并沿用原安装目录。只有源码时，请看[从源码运行](#从源码运行)。
2. **打开项目。** 选择可信的项目目录，创建会话。建议先确认 Git 工作区状态，方便区分已有修改与本轮生成的内容。
3. **连接提供商。** 在「设置 → 提供商」连接已有服务，或选择「添加第三方提供商」。使用兼容 OpenAI 的接口时，填写名称、服务地址和所需凭据，点击「获取模型」，勾选模型并保存。
4. **选择模型。** 在输入框附近选择智能体、模型和推理强度。第一次使用可以保留「默认」，先让模型分析项目，再决定是否授权修改文件和运行命令。

### 示例：排查一次重复提交

在包含表单的项目中，可以分三轮完成一次排查：

> **定位**：找到保存按钮到后端写入的完整调用路径。列出可能触发重复请求的位置，先只读分析，并给出文件和函数名。
>
> **修改**：只处理重复点击导致的并发提交。请求结束后恢复按钮状态，保留原有错误提示。说明每个修改的理由。
>
> **复核**：列出成功、失败和慢网络三种情况下的手动检查步骤，指出还有哪些情况需要服务端处理。

在差异视图里核对修改，用终端运行项目，再打开内置浏览器访问开发服务器。要回看第一轮的判断，悬停在会话旁的圆点上预览问题，点击即可跳回对应位置。

## 核心功能

| 工作场景 | 在 Koda 中可以做什么 |
| --- | --- |
| 管理多个项目 | 在侧栏切换项目、最近会话和置顶会话；用标签组整理同一任务涉及的页面，利用历史记录找回中断的工作。 |
| 跟进智能体执行 | 在时间线查看回复、工具调用、命令输出、文件变更和子代理进度。折叠连续操作，按需展开细节，处理权限请求和追问。 |
| 阅读与审查代码 | 打开项目文件，搜索内容，查看语法高亮和并排差异。结合会话说明逐行复核，确认实际修改范围。 |
| 运行与预览 | 使用基于 Ghostty‑VT 的终端运行命令，在内置浏览器查看本地页面、查找页面文字、处理下载及站点权限。 |
| 理解复杂结果 | 在会话中查看 Markdown、代码块、Mermaid 矢量图和原生交互组件，适合梳理调用链、状态变化与模块关系。 |
| 使用外部工具 | 通过 MCP 接入所需工具，在设置中管理连接；可用工具和访问范围取决于服务配置及授权。 |
| 调整阅读体验 | 切换明暗主题、界面语言和时间线宽度，按使用习惯设置快捷键、通知与输入提醒。 |

<p align="center">
  <img src="docs/assets/showcase-terminal.png" alt="会话时间线和内置终端" width="49%">
  <img src="docs/assets/showcase-diagram.png" alt="浅色主题中的矢量时序图" width="49%">
</p>

### 多提供商与推理强度

Koda 按**提供商和模型**记录推理偏好。切换模型时，客户端会对照目标模型的可用档位，避免把上一模型的选项直接带过去。工具栏、选择菜单、切换提示和子会话使用一致的档位名称。

下表说明 Koda 本地服务为常见模型提供的选择。每个模型另有「默认」，表示沿用服务默认行为；「关闭」则明确请求 `none`。

| 模型 | 可选推理强度 |
| --- | --- |
| `gpt-6-luna` 及其 `-fast` 版本 | 轻度、中、高 |
| `gpt-6.1-terra` 及其 `-fast` 版本 | 关闭、轻度、中、高、极高、Max、Ultra |
| `gpt-6.3-astra`、其余 GPT‑6 系列及更高主版本 | 轻度、中、高、极高、Max、Ultra |
| 通过兼容接口接入的其他模型 | 按模型系列区分，例如 Grok 4.6/4.7 提供轻度至极高，Gemini Flash 提供轻度。原生提供商沿用各自的协议。 |

「极高」对应 `xhigh`，与 `max`、`ultra` 分开。读取旧模型目录时，Koda 会根据实际请求参数识别曾用 `ultra` 表示 `xhigh` 的记录。**界面档位取决于模型目录，实际支持范围和费用由服务商决定。** 如果中转接口拒绝某个档位，可切回「默认」或选择已确认支持的强度。详见[模型规则](apps/desktop/src/workspace/servers/sidecar/reasoning.js)。

### 图片生成与编辑

在「设置 → 模型 → 作图设置」中启用作图，单独选择图片模型、接口及每个任务的请求数量。这样可以用一个模型分析代码，另一个模型制作界面素材。

- **从文字生成**：描述需要的图片，Koda 将请求交给配置的图片服务。
- **在原图上编辑**：从会话图片或已有生成结果进入编辑界面，输入修改要求，支持 PNG、JPEG 和 WebP。服务商需要提供对应的图片编辑接口。
- **保留原图**：先预览新结果，再选择保存到文件或确认写回会话。写回时新增图片，失败时保留结果，方便再次尝试。

### 浏览器与 Office 预览

Windows Release 将两个引擎与桌面程序一起分发。浏览器使用独立的 CEF 进程；Office 预览通过独立进程读取文档，可在侧栏翻阅 Word 页面、切换 Excel 工作表和查看 PowerPoint 幻灯片。

| 组件 | 2.0.1 本地 Windows x64 构建 | 使用说明 |
| --- | --- | --- |
| CLI 服务 | `2.6.7` | 安装包自带可执行文件和版本记录。 |
| 浏览器引擎 | `156.0.26.36` | 桌面端可在后台或首次打开时从本地归档准备运行库。 |
| Office 预览引擎 | `0.5.1.2` | 首次预览时准备。只读支持未加密的 `.docx`、`.xlsx`、`.pptx`，单个文件上限为 256 MiB。 |

部分中日韩字体包按需下载。离线环境缺少相应字体时，文档可能出现缺字。若引擎归档损坏且没有可用缓存，请使用完整安装包修复。

## 长会话导航与用量提醒

每个圆点对应一条可见的用户消息。排查持续多轮的问题时，可以先从预览卡片找出引入大量上下文或修改关键文件的那一轮，再返回正文阅读。

| 操作 | 效果 |
| --- | --- |
| 悬停圆点 | 预览问题、执行状态，以及可用的工具调用、变更文件、附件与 Token 统计。 |
| 点击圆点 / `Enter` | 跳到对应消息并短暂高亮。 |
| 导航获得焦点后使用 `↑` / `↓`、`Home` / `End` | 逐条切换预览，或移动到已加载范围的首尾。`Esc` 收起预览。 |
| 在溢出的导航区滚动 | 独立浏览圆点，保留正文阅读位置；到达已加载范围顶部后可继续加载历史。 |

**怎样理解颜色和数字？**

- 每次请求的输入量包含非缓存输入、缓存读取和缓存写入。预览可显示本轮单次请求峰值和相邻轮次的变化量；缺少可靠数据时显示未知，圆点为灰色。
- `272,000` Token 是缺少明确规则时使用的颜色参考线。模型上下文容量、个人提醒线和服务商阶梯计费边界分别显示。圆点变红并不一定意味着费用上涨。
- 可以全局或按提供商设置个人提醒线。发送前估算在本地完成，遇到图片、工具输出或模型变化等无法可靠估算的情况会撤回提示。提醒不会拦截发送，也不会触发上下文压缩。
- 历史用量按请求当时可确认的规则记录。没有当时的计费依据时，Koda 不用今天的价格回算旧记录。最终费用以服务商账单为准。

参见[会话圆点导航与长上下文提醒](docs/koda-session-navigation-input-alerts.md)，了解统计口径、分页和键盘操作。

## 性能与可靠性

| 优化位置 | 实现方式与实际作用 |
| --- | --- |
| 启动与会话恢复 | 本地保存近期会话需要的模型名称、档位和上下文信息。窗口可先显示已知信息，等服务返回最新目录后更新，减少首屏文字和按钮宽度的跳动。 |
| 长列表与流式回复 | 会话正文和代码视图按可见范围绘制。旧消息分页载入时保留阅读位置，圆点导航复用已计算的历史摘要，减少重复排版与统计。 |
| 文字与图表 | 使用 GPU 绘制字形轮廓和矢量图，缩放时保留清晰边缘。Windows 构建带有中日韩分词词典，减少对系统 ICU 组件的依赖。 |
| 后台浏览器资源 | 符合条件的隐藏标签页可冻结或休眠。系统会检查播放、下载、调试和待处理权限等状态，降低后台占用并减少对进行中任务的干扰。 |
| 引擎版本一致性 | 打包时把架构、版本、大小和 SHA‑256 写入桌面程序。使用本地引擎归档前进行校验，复用匹配的缓存，避免单独更新引擎造成版本错配。 |
| 配置与草稿 | 本地服务在 Koda 自己的目录下管理配置和服务注册，开发与发行环境分开。SQLite 与草稿日志用于保存工作区状态和恢复输入。 |
| Windows 安装与升级 | 安装向导先检查目标目录和磁盘空间，再临时解包。替换文件或登记失败时尝试恢复旧版本，降低升级中断的影响。 |

## 数据、权限与费用

Koda 可以在授权范围内读取或修改文件、运行命令和访问网络。使用在线模型、图片服务或外部工具时，相关代码、提示词、附件和工具输出可能发送给相应服务。请只打开可信项目，核对权限请求与实际改动，并避免提交密钥、个人数据或未获授权的材料。

Windows 本地发行通道默认使用 `%APPDATA%\Koda`，服务配置位于 `service\config`，服务状态位于 `service\state`。其他构建通道和自定义根目录可能不同。反馈问题时请对日志脱敏，避免上传完整配置、服务注册文件或会话数据库。

## Windows 自动升级

从包含更新器的 Koda 2 安装包开始，桌面端在启动约 10 秒后、随后每 10 分钟检查一次[本分支的签名清单](updates/koda/desktop/stable.json)。有更高的 2.x 正式版时，Koda 从同一仓库的 GitHub Releases 后台下载适合本机架构的完整更新包，包含 CLI、浏览器和 Office 预览引擎。

更新就绪后，可点击“安装并重启”，也可以继续工作，正常退出 Koda 时自动安装。关闭窗口后若仍驻留在托盘，请从托盘菜单退出。可在**设置 → 常规 → 更新**关闭自动检查或退出时安装，也可随时手动检查。直接解压 ZIP 运行的副本只提供安装包下载。未集成此功能的旧版本需要先手动安装一次新版。

发布者请参阅[更新签名与发布流程](docs/koda-updates.md)。仅推送代码或创建普通 GitHub Release 不会触发升级。

## 从源码运行

本 README 对应 [`koda-v2.0-workspace`](https://github.com/zh2100/koda-opencode/tree/koda-v2.0-workspace) 分支。以下命令以 Windows x64 为例。准备 Git、Rustup、MSVC C++ Build Tools、Windows SDK、PowerShell 及 Bun 或 Node.js 18+。仓库通过 `rust-toolchain.toml` 锁定 Rust 版本。

```powershell
git clone --branch koda-v2.0-workspace --single-branch https://github.com/zh2100/koda-opencode.git
cd koda-opencode
cargo fetch --locked
cargo run -p opencode-desktop -- --live
```

开发模式需要可用的 CLI 服务。首次编译还需获取 Rune、PsychoScript 和终端相关依赖。若只调整界面，可用 `pwsh scripts/dev-fast.ps1` 启动快速开发模式，支持内置 JavaScript 插件热重载。

### 构建 Windows x64 安装包

```powershell
$env:KODA_VERSION = '2.0.1'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_VERSION = '2.6.7'
$env:KODA_BUNDLE_CLI = '1'
pwsh apps/installer/scripts/package.ps1 -Out build/artifacts-koda-local -Profile release -Arch x64
```

首次打包需要下载 CEF 与 BetterOffice 依赖，并使用支持 Zstandard 的 Windows `tar.exe`。如果已有已验证的 CLI，可用 `KODA_CLI_SOURCE` 指定其绝对路径。输出包括安装器 `-setup.exe`、更新包 `.tar.zst` 和兼容归档 `.zip`。

仓库同时保留 macOS、Linux 和 WebGPU 入口。内置浏览器、听写及桌面更新等能力受平台限制。各平台依赖、打包、版本校验和常见故障参见[完整构建说明](docs/koda-build.md)。

## 参与开发

| 目录 | 用途 |
| --- | --- |
| [`plugins/`](plugins/) | 内置 JavaScript 插件、面板、命令与服务来源。 |
| [`features/`](features/) | 设置、项目、会话、审查、Office 预览等独立 Rust 功能。 |
| [`crates/`](crates/) | 界面组件、会话视图、代码视图、存储、终端、浏览器通信与插件运行时。 |
| [`apps/`](apps/) | 原生桌面端、Web 入口、Windows 安装器以及浏览器和 Office 引擎。 |

提交前请阅读[开发约定](AGENTS.md)，运行 `pwsh scripts/guardrails.ps1` 或 `scripts/guardrails.sh`，并通过实际应用、场景或 fixture 核对改动。

[架构与模块索引](ARCHITECTURE.md) · [加速本地编译](docs/fast-builds.md) · [插件开发](crates/opencode-plugin-spec/docs/writing-a-plugin.md) · [Windows 安装向导](docs/koda-installer-design/README.md)

## 反馈与许可

由 [zh2100](https://github.com/zh2100) 维护。欢迎通过 [GitHub Issues](https://github.com/zh2100/koda-opencode/issues) 提交问题，附上 Koda 版本、操作系统、复现步骤和脱敏后的错误信息。

感谢 OpenCode、Rune 及相关开源项目。项目采用 [MIT 许可证](LICENSE)，随附组件的版权与许可见[第三方声明](THIRD_PARTY_NOTICES.md)。
