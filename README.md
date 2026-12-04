# Koda Desktop

Koda 是面向本地项目的 AI 编程桌面应用，基于 [OpenCode](https://github.com/anomalyco/opencode) 开发。在一个工作空间内完成代码问答、文件修改、终端操作、会话管理和图片生成／编辑，并通过自有提供商、MCP 与技能扩展能力。

[源码仓库](https://github.com/zh2100/koda-opencode) · [已发布版本](https://github.com/zh2100/koda-opencode/releases) · [问题反馈](https://github.com/zh2100/koda-opencode/issues)

> **源码与安装包是两回事。** `dev` 是本仓库的默认开发分支。桌面版目标版本 `v1.1.4` 增加健康检查暂时失败时的布局保持，避免侧边栏因布局回退意外展开，并改善 Windows 桌面端供应商请求的系统代理支持，详见[发布说明](specs/release-v1.1.4.md)。跨平台安装包由 [GitHub Actions](https://github.com/zh2100/koda-opencode/actions/workflows/koda-release.yml) 构建并检查；只有构建完成且 Release 发布后才可下载，不代表当前安装程序已更新。此次发布尚不能保证解决所有“与提供商通信失败”。

## 桌面版下载

可在[最新正式版下载页](https://github.com/zh2100/koda-opencode/releases/latest)选择对应系统和架构：

| 系统    | 架构                                 | 安装格式            |
| ------- | ------------------------------------ | ------------------- |
| Windows | x64                                  | `.exe`              |
| macOS   | Intel（x64）、Apple Silicon（ARM64） | `.dmg`、`.zip`      |
| Linux   | x64、ARM64                           | `.AppImage`、`.deb` |

Release 同时提供 `SHA256SUMS.txt` 和 Windows／macOS／Linux 自动更新文件；macOS 更新文件同时包含两种架构。macOS 未配置 Developer ID 签名时请使用对应架构的 DMG 手动更新。Windows x64 内置 GDAL，其他平台不内置。

## 功能概览

- **项目与会话**：围绕本地目录持续对话，查看历史、文件变更与终端结果。
- **自带提供商与模型**：连接受支持的模型提供商，或配置自定义 API 地址；聊天模型与图像模型可分别选择。
- **编程工具**：按权限读取、搜索、修改文件和执行命令；可接入 MCP 服务、技能与项目指令。
- **图像工作流**：独立图像生成、遮罩编辑、结果预览与下载；会话图片结果支持历史读取和继续编辑。
- **桌面与 Web 界面**：Electron 桌面客户端、共享 Web 界面和 CLI；支持多语言及 RTL 布局。

工具能否执行取决于权限、提供商能力和具体配置。模型调用、图片生成和外部工具可能产生费用；文字中声称“已生成”不等于真实图片交付。

## 本轮源码更新

- **模型切换与推理档位**：切换模型或提供商时不再沿用旧模型的会话档位；明确选择“默认”后不会捡回旧档位，普通消息与命令提交保持模型和档位一致。已完成离线回归，真实供应商兼容性仍取决于对应接口契约。
- **恢复普通文本兼容性**：普通模型回复无需私有 `[text]` 首行即可流式显示并保存；仍兼容旧首行，保留图片授权和回执验证。
- **调整上游托管服务入口**：禁用 `opencode`、`opencode-go` 和指向 `opencode.ai`／`opncd.ai` 的托管入口，移除默认的官方账户、分享、远程 Web UI 回退和上游 CLI 更新路径。
- **模型目录本地化**：构建使用仓库内的目录快照，默认不从上游托管目录刷新；普通提供商、自定义非上游地址仍可使用。
- **会话回滚与测试工具**：完善回滚后的历史刷新，并补充图片资源诊断、完整 CPU profile 留存和相关回归测试。

这里的“本地化”**不是全机断网或完全离线运行**。用户选择的模型 API、MCP、插件、依赖安装、搜索工具下载及 Koda 的 GitHub 更新仍可能联网。源码中保留的 `@opencode-ai/*` 包名、`OPENCODE_*` 配置键、历史协议和版权信息用于兼容，不应批量删除。

## 连接提供商

1. 打开项目，进入 **设置 → 提供商**。
2. 选择已有提供商，或在 **添加厂商** 中填写提供商名称、API 基础 URL 和 API 密钥。
3. 保存后展开详情，点击 **获取模型列表**，勾选要用于聊天的模型。
4. 回到对话，在模型选择器中选择模型后提问。

请使用提供商文档给出的地址和模型 ID。模型列表、附件支持、上下文大小及工具能力由实际服务决定，“OpenAI 兼容”并不意味着所有接口完全相同。不要在 Issue、截图或提交中放入 API 密钥、私人会话或完整配置。

## 图像生成与编辑

在 **设置 → 模型 → 独立图像生成** 中启用功能，选择已连接的图像模型，或填写 `provider/model`。图像模型可与聊天模型不同，使用对应提供商的凭据。

| 提供商的接口契约                                  | 选择的图像接口                   |
| ------------------------------------------------- | -------------------------------- |
| `/images/generations`，返回内嵌 `b64_json`        | OpenAI Images                    |
| `/chat/completions`，在响应中返回内嵌 Base64 图像 | OpenAI 兼容对话                  |
| Gemini 或 DashScope 原生图像协议                  | Google Gemini 或阿里云 DashScope |

保存设置后，可在会话中提出绘图要求。只有返回受支持的真实图像数据才算交付；仅有图片网址或“已完成”文字不构成有效回执。编辑入口、格式和遮罩能力以所选接口及界面支持为准，不能从聊天模型的名称推断生图能力。

## 从源码运行

### 环境

- Git、Node.js 和 Bun；工作区声明的 Bun 版本为 **1.3.14**，以根目录 `package.json` 为准。
- Windows 原生构建还需 Python 和 Visual Studio Build Tools 的 **使用 C++ 的桌面开发** 工作负载。
- 原生进程锁模块必须为目标平台和架构构建，不提交本机生成的 `.node` 文件。

```powershell
git clone https://github.com/zh2100/koda-opencode.git
cd koda-opencode
git switch dev
bun install
```

### 桌面开发

若需调试本轮 Core／CLI 修改，在 PowerShell 中设置生产渠道并先执行源码预构建，再直接启动开发界面：

```powershell
$env:OPENCODE_CHANNEL = "prod"
bun run --cwd packages/core build:native-lock
cd packages/desktop
bun run prebuild
bunx --no-install electron-vite dev
```

根目录的 `bun run dev:desktop` 适合一般界面开发，但其 `predev` 会下载预编译 CLI，仅设置渠道不会让它使用本轮 Core 修改。上面的命令显式跳过该下载步骤；依赖安装和相关资源准备仍可能联网。不要将开发运行指向需要保护的正式配置、会话数据库或正在使用的桌面服务；测试请使用独立 HOME/XDG 和临时项目。

Web 开发入口为 `bun run dev:web`；它需要单独运行并配置可连接的本地服务，不能将仅启动前端视为完整桌面环境。终端开发入口为 `bun run dev`。

## 构建 Windows x64 安装包

在 Windows x64 原生工具链就绪并安装依赖后：

```powershell
$env:OPENCODE_CHANNEL = "prod"
bun run --cwd packages/core build:native-lock
cd packages/desktop
bun run build
bun run package:win -- --x64 --publish never
```

输出为 `packages/desktop/dist/Koda-desktop-win-x64.exe`。`--publish never` 不上传附件；构建成功也不等同于签名、安装升级和真实供应商验收完成。

可选 GDAL 打包需要完整的目标平台运行目录。相关准备脚本、固定依赖和发布资源检查位于 `packages/desktop/scripts/`；不要将本机目录或凭据写入源码。其他平台必须在对应工具链和架构上构建、验证。

## 测试与验证

**从对应包目录运行测试和类型检查，不在根目录运行测试。** 例如：

```powershell
cd packages/core
bun typecheck
bun test test/image-response-frame.test.ts test/session-runner.test.ts test/session-runner-recorded.test.ts
```

```powershell
cd packages/app
bun typecheck
bun run test:unit
```

浏览器回归需要 Playwright 和对应浏览器；生产构建、隔离服务、资源诊断及性能测试有各自配置。手动性能工具不应当作无泄漏、长期有界或完整产品验收的证明，详见 [性能测试说明](packages/app/e2e/performance/README.md)。

本次文本首行修复已完成 305 项定向测试、Core／CLI 类型检查及安装包解出的 CLI 对照验证；这不是全仓全量测试或桌面整体验收通过的声明。GUI、安装升级、真实供应商及图片资源长期行为仍需按各自门槛验收。

- [文本首行修复方案](specs/provider-text-framing-repair-plan.md)
- [修复实施记录](specs/provider-text-framing-repair-results-2026-11-30.md)
- [文本修复验收摘要](specs/provider-text-framing-acceptance-2026-11-30.md)
- [本轮源码同步验证摘要](specs/source-update-validation-2026-11-30.md)

## 目录导航

| 路径                                                | 用途                                   |
| --------------------------------------------------- | -------------------------------------- |
| `packages/app`                                      | 共享 Web 界面与浏览器测试              |
| `packages/desktop`                                  | Electron 主进程、桌面集成和打包        |
| `packages/core`                                     | 会话运行、工具、提供商集成和持久化核心 |
| `packages/llm`                                      | 模型协议、请求转换与流解析             |
| `packages/schema`、`packages/protocol`              | 公共数据与协议定义                     |
| `packages/server`、`packages/client`                | 服务端 API 与客户端                    |
| `packages/opencode`、`packages/cli`、`packages/tui` | CLI 入口、兼容实现与终端界面           |
| `specs`                                             | 实施方案、验收摘要与历史技术记录       |

修改公共 Protocol 或 Server `HttpApi` 后，在 `packages/client` 运行 `bun run generate`，不要手改生成客户端。贡献前请阅读 [AGENTS.md](AGENTS.md)，提交只包含明确审查的源码、测试和文档。

## 反馈与许可

[提交问题](https://github.com/zh2100/koda-opencode/issues/new)时请提供版本、系统、架构、复现步骤、预期与实际结果，以及脱敏错误提示。避免上传密钥、私人文件、会话数据库和未经检查的原始日志。

本项目采用 [MIT 许可证](LICENSE)。Koda 基于 OpenCode 及其他开源项目开发，保留其许可证和来源声明。
