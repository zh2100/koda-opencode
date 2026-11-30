# Grok 在 Koda 中提示 `Provider request failed`：诊断与修复方案

状态：2026-11-30，已实施自定义中转错误诊断，并完成[验收与跨协议检查](evidence/grok-provider-diagnostics-20261130/acceptance.md)。尚无证据支持第二步的请求兼容性改动。适用范围：Koda v1.0.9 的自定义中转聊天，重点为 `grok-4.6`、`grok-4.7`。不涉及供应商重命名、GPT 的冷启动修复或图片生成。

## 已知与未知

- 用户已确认上游正常，Grok CLI 能用。这说明存在可用调用路径，不证明 CLI 与 Koda 走相同接口、发送相同参数或使用相同授权方式。无需重新验证供应商可用性。
- Koda 发布提交 `56423a2d8999eb425f82441684e5f1ff36136d33` 的中转目录将自定义模型映射为 `@ai-sdk/openai-compatible`（`packages/core/src/relay-catalog.ts`）。此前隔离测试里，两个模型各向模拟传输提交一次 `POST /v1/chat/completions`，`high` 对应 `reasoning_effort: "high"`，均可解析标准推理和正文流。这是简化的纯文本请求，不覆盖实际会话的系统上下文、工具及工具历史。
- 独立实验 `.tmp/grok-error-wire-20261129/result.log`：400、404 分类均为 `InvalidRequest`，会话文案相同；401 正常映射为鉴权失败；HTTP 200 的 SSE 错误帧生成 `provider-error`，会话发布器写入通用文案。每个样本一次模拟请求。**可确认的是错误信息丢失，不是历史故障的具体原因。**

## 对照 GitHub 上游

已读取 `anomalyco/opencode` 的固定提交 `71b7284eca5fd20a31cd87bd87902b422640a980`，不是拿本地旧 `upstream/dev` 当作最新实现。

| 上游源码与做法 | Koda 应借鉴什么 |
| --- | --- |
| [xai.ts：`configure`、`responsesRoute`、`chatRoute`](https://github.com/anomalyco/opencode/blob/71b7284eca5fd20a31cd87bd87902b422640a980/packages/ai/src/providers/xai.ts)：原生 xAI 的 `model` 默认指向 Responses，同时提供显式 Chat。 | Koda 的 `packages/llm/src/providers/xai.ts` 本身也有这两个入口；本案测试的却是自定义中转，不是原生 xAI。问题不等于“缺一个 xAI 适配器”。上游默认值也不是该中转或 Grok CLI 实际使用 Responses 的证据。 |
| [executor.ts：`statusError`、`httpFailure`](https://github.com/anomalyco/opencode/blob/71b7284eca5fd20a31cd87bd87902b422640a980/packages/ai/src/route/executor.ts)：将 HTTP 状态及响应信息交给 `classifyProviderFailure`。 | Koda 的 `packages/llm/src/route/executor.ts` 已有状态分类；应保留分类到 UI，而不是重写 HTTP 客户端。不要照搬上游回显响应正文或目标 URL 的行为。 |
| [openai-chat.ts：`step`、`fromRequest`](https://github.com/anomalyco/opencode/blob/71b7284eca5fd20a31cd87bd87902b422640a980/packages/ai/src/protocols/openai-chat.ts)：流内 `error` 也分类；按能力生成 `stream_options`，有活动工具时才带 `tool_choice`。 | Koda 的 `packages/llm/src/protocols/openai-compatible-chat.ts` 复用本地 `OpenAIChat.protocol`；后者当前固定发送 `stream_options`，有 `request.toolChoice` 就发送 `tool_choice`。两项是可检验的差异，不是已证实的拒绝原因。 |

## 第一步：把一次失败定位到正确阶段（可独立交付）

1. 在 `packages/llm` 依据已有 typed reason 和真实观测生成安全摘要：阶段（本地构造、传输未得到响应、收到 HTTP 拒绝、流内错误、解码失败、未知）、原因枚举、实际 HTTP 状态（可缺省）、协议枚举。400/422 表示请求被拒绝，不推断具体参数；404 表示接口或资源未找到，不武断写成模型不存在。流内 `error.code` 不得伪装成 HTTP 状态。无响应不能写成“上游未收到”。
2. 在 `tool-error-projection.ts` 和 `packages/core/src/session/runner/{llm,publish-llm-event}.ts` 让抛出的 `LLMError` 与 `provider-error` 事件均经过同一安全投影；区分阶段，但不改变中断、已输出文本、上下文压缩和单次终结语义。保留已有鉴权、限流、附件本地校验提示。只改文案无法恢复已经丢掉的流内类别，须在解码处先提取白名单分类。
3. 在现有错误结构上优先使用可选的安全字段；旧事件缺字段仍可回放。App 用 i18n 展示，例如“中转拒绝了请求（HTTP 400）”和“已开始接收响应，但中转在流中报告错误”。若扩展公共 Protocol/Server 契约，从 `packages/client` 运行 `bun run generate`，不手改生成文件。不得把诊断串回送进模型上下文。
4. 安全边界：UI、持久化事件和日志均不记录请求/响应正文、SSE 原文、提示词、工具参数、Header、Key、完整 URL 或上游自由文本。未知错误保留“无法分类”；不把一段未经验证的上游文字当作修复指令。

## 第二步：只修证实的请求差异

优先使用已有故障的脱敏元数据：接口类型、HTTP 状态、是否收到 SSE 错误、是否已有正文、是否含工具及所选推理档位。若同一中转已有 CLI 成功记录，可比较相同模型、相同场景下的路径后缀和字段是否存在，不收集字段内容。没有记录就标未知，不从后台无记录推导出“本地未发出”。

| 证据 | 处理与放行条件 |
| --- | --- |
| Chat 路径不匹配，且中转明确支持 Responses | 在该中转范围内提供显式协议选择，沿用原 `baseURL`、密钥绑定和上游模型 ID。旧配置仍默认 Chat。用只接受目标路径的夹具验证请求体、鉴权绑定和流解析同时切换；不根据 `grok` 名称猜协议，不回退到官方域名，不试发两种请求。单个 404 不足以启动此改动。 |
| 同一路径，单字段对照能重现 400/422 | 在协议序列化或该中转能力配置处修对应字段，候选包括 `reasoning_effort`、`stream_options` 和无工具时的 `tool_choice`。先写“仅改变该字段便由失败转为成功”的契约测试。不得静默降低用户所选推理档位或对所有兼容模型移除字段。 |
| HTTP 200，随后出现错误帧或合法帧被误拒 | 真正的错误帧要准确显示，不得吞成成功。若是解码器不兼容，使用不含用户数据的最小帧序列，只支持已确认的变体；保留非法帧负例和已输出正文。 |
| 证据不足或同形请求均能成功 | 停在第一步，只发布已验证的诊断改进；不宣称 Grok 兼容性已修好。 |

## 验收与回退

- LLM：固定两个 Grok 模型，覆盖纯文本、带工具的首轮、带工具历史的后续轮；分别对正常流、400/404/422、401/403、429、5xx、HTTP 200 流内错误、解码失败作断言。本地拒绝应为 0 POST；单轮对照每次恰好 1 POST，无隐式重发或协议探测。另用非 Grok 中转模型守住旧行为。
- Core/App：验证阶段与状态在桌面会话可见；输出一半再失败时保留部分正文，刷新仍只有一次失败；旧事件仍可显示，现有上下文压缩条件不变。用合成敏感串断言 UI、事件、日志及后续模型请求均未泄漏。
- 第二步单独提交：必须先有同一夹具的修复前失败、修复后成功、未选新行为的对照不变。在各受影响包目录运行专项测试和 `bun typecheck`。发布诊断与发布协议改动分别决策；回退后旧配置、模型选择及历史可读。默认仅隔离模拟，不重启现用 Koda，不访问真实供应商、不触发付费请求。
