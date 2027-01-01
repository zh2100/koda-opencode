# Koda Ultra：P0 能力清单与 P1 请求验证

2026-12-29 · Windows x64 · [实施方案](koda-ultra-implementation-plan.md) §6.3、§7

**结论：参数修复沿用随包 CLI 2.6.7；自动委派保持关闭。** 旧 Ultra 选择可以继续使用普通极高。完整委派需要配套 Core 支持投递、执行限制和作业恢复。当前版本不生成 `koda-ultra`，不声明 `koda.ultra.v1`，不修改系统指令、用户输入、权限或队列策略。

## P0 基线

| 核对对象 | 结果 |
| --- | --- |
| 桌面 | `koda-v2.0-workspace` / `bbda38f99e`，2.0.2；使用当前工作区构建调试版 |
| CLI | 已验证的 Windows x64 2.0.2 安装产物内 `koda-cli.exe --version` 返回 `opencode v2.6.7`；与本地 2.6.7 缓存及隔离运行副本一致 |
| CLI SHA-256 | `EEA8F02C886AB2ED94A2B7C67B1BCEE03FB63F813C3BFB8492794A475BE0865F` |
| 服务端参考 | [官方 v2.6.7](https://github.com/anomalyco/opencode/tree/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages)，相邻 `opencode-server` 工作区是 2.7.0，未用于打包或运行 |
| 桌面参考 | 上述标签缺少 `packages/app`，另对照官方 `b75b158396` 的 [variant.ts](https://github.com/anomalyco/opencode/blob/b75b158396/packages/app/src/providers/models/variant.ts)、[selection.ts](https://github.com/anomalyco/opencode/blob/b75b158396/packages/app/src/composer/selection.ts) 和 [submit.ts](https://github.com/anomalyco/opencode/blob/b75b158396/packages/app/src/composer/submit.ts) |

## P0 能力清单

下表的运行观察来自随包 CLI、临时观察插件和本地接收端。代码依据均相对官方 `packages/`。没有启动子代理或运行真实上游任务。

| §6.3 检查项 | 运行观察与源码依据 | 决策 |
| --- | --- | --- |
| 推理参数 | `model.transform` 后仍会按能力重建、按配置覆盖变体。`ctx.model.list()` 返回最终目录，`experimental.model.resolve` 可在 `withVariant()` 前替换 `event.model`。见 `core/src/config/plugin/provider.ts`、`session/runner/model.ts`、`model-resolver.ts` | P1 可独立交付。保留 provider 和模型，只改缺失的兼容 ID |
| 主请求策略 | 实测 `prompt`、`context`、`title`、`model.request`、`http.request`、`experimental.ws.send`。`context` 可见模型、代理和工具；`ctx.session.get` 可查父会话。标准 Astra 主请求仍有 GPT 委派限制。见 `core/src/session/model-request.ts`、`plugin/optimize.ts` | 可复用请求钩子。工具存在或 `xhigh` 不能证明用户授权；仍需可信选择来源和按步策略 |
| 选择与投递 | `experimental.step` 只有 `sessionID`、`first`、`messages`；`core/src/session/runner/llm.ts:227–246` 先 `prepareContext`，再 `inbox.promote`、`loadContext`。桌面 `apply_choice()` 跳过 Queue | 需要 Core 在实际投递时关联消息、选择和本轮身份，必要时重新解析上下文。不能提前切换当前任务 |
| 执行限制 | 插件有工具和权限钩子。`core/src/tool/plugin/{subagent,codemode-agents}.ts` 分别检查权限及深度；`session/subagent-depth.ts` 默认 2。单个工具回调不能覆盖所有启动、恢复与执行入口 | 需要执行层共用额度，限制深度、步骤、工具和写入范围，并复核审批后的资格 |
| 后台生命周期 | `subagent` 可在作业仍为 `running` 时返回。`plugin/src/promise/session.ts` 的 `experimental.idle` 可见部分后台活动，失败或中断后不触发。运行时插件上下文没有完整的队列及作业管理接口 | 需要与 Core 作业终态、取消和重启恢复关联；不能按工具返回释放额度。未实测停止、重启和并发限制 |

## P1 变更

- [受管插件](../apps/desktop/src/workspace/servers/sidecar/reasoning.js)取消自动生成的 Ultra。对原本提供该档位的 GPT 聊天模型，缺失的 `ultra`、`native-ultra`、`koda-ultra` 优先使用目录中的 `xhigh`，其次使用实际为极高的旧 `ultra`，两者都没有则使用默认。复用原变体的设置、摘要、加密推理等选项。有效同名预设按自身配置处理。
- 在最终目录核对 `settings.reasoningEffort`、`settings.reasoning_effort`、`settings.reasoning.effort`、`extraBody` 和 `body`。受检查的 OpenAI 路由若仍有无效 Ultra 值则拒绝请求；兼容映射若发现极高被覆盖或协议字段不匹配，也会给出原因。保留用户原文件。其他插件在解析完成后修改请求的行为不在此保证内。
- [选择器](../crates/session-view/src/pickers/effort.rs)按上游模型识别旧档位，优先显示唯一的规范极高，旧服务只有别名时沿用该 ID。可识别的 GPT 同名自定义档位显示提供商。沿用官方显式选择、继承、速度共享和提交比较规则；旧 ID 的兼容映射是 Koda 扩展。
- [目录缓存](../apps/desktop/src/workspace/lifecycle/launch/saved/catalog.rs)升至 v2，丢弃 v1 目录快照，仅补充识别上游别名所需的模型名；旧极高只缓存判别值。未迁移偏好、会话或数据库。缓存不能确认当前连接的有效档位。
- [提交状态机](../apps/desktop/src/session/inbox/submit.rs)对涉及兼容 ID 的发送等待当前工作目录的实时模型列表，最长 5 秒。草稿文字、路径或选择变化会取消等待；超时或迁移到冲突的极高预设时保留草稿并提示。普通档位沿用原发送流程。

## 本地接收端与桌面隔离运行记录

独立配置、数据、状态、缓存与回环端口。先用旧插件复现，再用相同随包 CLI 运行新插件；另启动实际桌面并通过它管理的服务发送。接收端只记录协议字段等脱敏信息，捕获后主动返回 HTTP 400 `local capture only`，WebSocket 同样主动结束。**成功捕获仅证明发出的参数；没有真实上游响应、用量、费用或质量数据。**

| 项目 | 观察结果 |
| --- | --- |
| 修复前 | `gpt-6.3-astra` 的 Chat `reasoning_effort` 和 Responses `reasoning.effort` 都可复现 `ultra` |
| 旧会话续发 | 用旧插件分别创建 Chat、Responses 会话并捕获 `ultra`；替换为新插件后，通过 `run -s` 续发原会话，不传 `-m`。两条主请求均变成 `xhigh`，保留各自的模型、协议与 GPT 委派限制 |
| 桌面显示 | 用 `--fixture` 的 `session` 场景检查输入框：旧的无效 `ultra` 和目录缺失的 `koda-ultra` 均显示 `Extra High`；无极高档时不再显示旧选项；有效同名预设显示 `koda-ultra (chatlocal)` |
| Chat Completions | 兼容接口 `/v1/chat/completions`，三种兼容 ID 均捕获 `reasoning_effort: "xhigh"`，无额外的 Responses 推理字段 |
| Responses | 兼容接口 `/v1/responses`，三种兼容 ID 均捕获 `reasoning.effort: "xhigh"`；另核对原生 HTTP 和 WebSocket `response.create`，保留原协议 |
| 同会话切换 | 原生 Responses 依次提交 Max → 高 → `koda-ultra` → 极高 → 默认。高通过 `configuration_update` 生效，两次极高为 `xhigh`，默认最后一条更新为该模型的 `medium`。对应 `core/src/session/runner/to-llm-message.ts` 和 `ai/src/effort-updates.ts` |
| 普通档与覆盖 | 极高、Max、高分别仍为 `xhigh`、`max`、`high`；Terra 保留 `none`，Luna 为低、中、高三档。禁用推理的样例没有推理字段。旧 `ultra=xhigh` 可用，旧别名与规范 ID 并存时也能解析。自定义 `ultra=medium`、`koda-ultra=low` 均按原设置发送；极高样例保留 `summary: "auto"` 与 `reasoning.encrypted_content` |
| 冲突 | 模型别名下的 `settings.reasoning_effort: "ultra"`、`body`、`extraBody` 无效值、显式能力重建的无效 Ultra 均在接收前被拦截。兼容 ID 映射到 `xhigh=low` 或仅含 Responses 嵌套字段的 Chat 极高时拒绝；Responses 嵌套字段有效 |
| 插件同步 | [桌面同步逻辑](../apps/desktop/src/workspace/servers/sidecar/reasoning.rs)保留用户自建的同名文件并记录 `unmanaged`，调试 `OPENCODE_DESKTOP_REUSE_SERVER=1` 未改插件。普通启动时同一隔离服务进程从旧目录 `low/medium/high/xhigh/max/ultra` 更新为 `low/medium/high/xhigh/max`，同步文件与源码 SHA-256 一致。随后复验两种 HTTP 协议和无效覆盖 |

## 真实上游调用（Chat Completions）

沿用当前已连接的 OpenAI 兼容提供商、HTTPS 地址和 `gpt-6.3-astra`，使用随包 CLI 2.6.7 的 `--standalone` 和本工作区的受管插件。每次使用独立空目录和新会话，简化系统消息、移除工具、关闭重试，输出上限 256 token。临时观察插件核对出站模型、地址、协议、`reasoning_effort` 和响应状态。每次只请求回显一次性随机校验串。

| 选择 ID | 实发 `reasoning_effort` | HTTP | 校验串 | 耗时（含 CLI 启动） | CLI 用量（输入 / 输出 / 推理） |
| --- | --- | --- | --- | ---: | ---: |
| `ultra` | `xhigh` | 200 | 一致 | 6.67 秒 | 327 / 10 / 0 |
| `native-ultra` | `xhigh` | 200 | 一致 | 6.41 秒 | 326 / 9 / 0 |
| `koda-ultra` | `xhigh` | 200 | 一致 | 6.39 秒 | 327 / 10 / 0 |
| `xhigh` | `xhigh` | 200 | 一致 | 7.19 秒 | 326 / 9 / 0 |
| `max` | `max` | 200 | 一致 | 8.87 秒 | 327 / 12 / 11 |

五次均收到流式响应，结束原因均为 `stop`。以上结果确认该提供商接受修复后的请求并能正常返回文本。回显任务无法证明提供商内部如何应用推理强度，也不足以比较模型质量或估算实际费用。正式桌面服务未替换插件，Responses HTTP 和 WebSocket 仅做了本地接收验证。

## 验收边界与回滚

以上覆盖方案 A01–A05、A15 的部分场景。P1 未启用任何新委派权限。后续隔离安装、队列及配套 CLI 的验证另见 [P2–P5 开发预览与验收记录](koda-ultra-preview.md)。

桌面 `cargo build -p opencode-desktop --locked`、`cargo check -p session-view --examples --locked`、`scripts/web.ps1 -Check`、`scripts/guardrails.ps1`（11/11）、插件 `node --check` 和 `git diff --check` 均通过，编译仍有既有警告。为完成 Web 检查，同时修正了诊断计时器、跨目标构建标识依赖和原生图片工具的编译条件。复核时运行 `--live`，比较桌面同步文件与仓库源码，核对当前服务版本、`/api/model` 和本地接收结果。仅文件一致不足以确认运行时已加载。

后续版本回滚时，先停止新增自动任务并核对在途作业，再切回包含本修复的桌面构建和已核对的 CLI 2.6.7。保留原配置、历史及偏好。确认当前服务已载入兼容插件，并复核旧选择、普通极高和 Max。若同名插件非受管或同步失败，先排查文件所有权和服务来源，不覆盖用户文件；避免回到仍会生成无效 `ultra` 的原始 2.0.2 插件。
