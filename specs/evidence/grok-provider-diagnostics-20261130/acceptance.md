# Grok 中转：错误诊断修复验收

范围：[修复方案](../../grok-provider-failure-repair-plan.md) 第一步，工作区源码与隔离 production Web 构建。首次验收未请求真实供应商；后续的一次授权实测单列于文末。未改动安装态。本轮没有证据支持方案第二步，不调整 URL、鉴权、模型 ID、工具或推理档位。

## 可复查的行为

- HTTP 分类沿用现有 executor；会话只投影固定摘要和实际 HTTP 错误状态。不从响应正文、流内 `error.code` 或错误字符串拼接状态码。Chat 解码器标记观察到的流内错误；Core 合成的 `provider-error` 不冒充上游错误。未知或旧事件按原行为处理。
- 沿用既有 `Step.Failed` 字符串契约、终结和回放路径。供旧客户端阅读的英文安全摘要，在新客户端按白名单精确匹配后本地化。没有新增公共 API 字段、请求探测、日志采集或重试策略。
- **次数的例外**：现有 `packages/llm/src/route/executor.ts` 对可重试错误最多已有两次重试。持续 429（限流）/503 的夹具各计 3 次模拟传输，非重试 HTTP 拒绝与流内失败各 1 次，本地准备拒绝 0 次。保持现有语义，并非所有状态都只发一次。

## 结果

原始样本在 `.tmp/grok-repair-nov30/<样本名>/result.log`。均为合成输入，独立临时用户目录。未读取用户密钥或错误请求。

| 层次 | 样本与结果 |
| --- | --- |
| LLM | `llm-verified` 69/69；`compatible-tests` 6/6。覆盖 HTTP 400/401/403/404/422/429/503、流内类别与未知码、非法帧、请求准备与传输次数、工具请求及工具历史。 |
| Core | `core-tests` 164/164。真实 runner 和模拟 HTTP 测试：Grok 4.6 的 HTTP 404 与 Grok 4.7 的部分正文后 SSE 限流各一次 POST；会话回放正确，下一轮成功且不含诊断文案及合成私有内容。 |
| 成功流回归 | `cold-success` 5/5。两个 Grok 与三个 GPT 中转模型，各一次模拟 POST、原模型 ID、原 Chat 路径与 high 档位，收到正文和终结。 |
| App | `i18n-cold-30s` 13/13；`cards-01` production Web + 模拟 V2 服务，Chromium 3/3：中文 404、中文流内失败、旧泛化错误原样可读。 |
| 类型检查 | Schema、LLM、Core、App 分别从包目录执行 `bun typecheck` 通过。 |
| 流式时间线对照 | `before` 与 `after-static` 各一份 production 浏览器样本，24 轮历史、12 个增量，完成时间 3152 / 3155 ms，增量全部到达。单样本不判定性能趋势。 |

保留的非通过样本：`llm-tests` 中 429 在测试虚拟时钟等待已有重试；最终用即时 `retry-after-ms` 和实时时钟验证真实次数，未改生产重试逻辑。`i18n-tests` 首次冷启动触及 5 秒测试时限；独立 30 秒上限样本通过。`after` 完成构建但超过预览启动时限；`after-static` 对同一构建单独运行通过。

## 尚未证明

未复现用户历史真实失败，不能宣称已修好其 Grok 调用。真实安装态尚未验收。若已有记录，只需新错误卡的阶段、状态码（若有）以及是否先收到部分文本；不要补发请求、提交完整请求体/响应、日志或凭证。

## 追加：用户授权后的真实中转验收

工作区 `OpenAICompatibleChat` + `LLMClient.stream` 使用本机目录中唯一匹配、启用且实体绑定一致的 `grok-4.7` 中转配置。只发送一条要求回复 `OK` 的合成提示，`reasoning_effort: high`，输出上限 128 tokens，无工具、无历史、无协议探测。测试传输限定已配置的 HTTPS Chat 端点、禁止跟随重定向，并以独占标记限制为一次网络提交。

结果：**1 次 POST，HTTP 200，`text/event-stream`，解码正文恰为 `OK`，终止原因为 `stop`，无错误事件**。从配置检查到流完成约 2.53 秒。脱敏结果：`.tmp/grok-live-acceptance-20261130/result.json`。没有查询账单或运行已安装桌面端；本次只证明这条真实纯文本路径可用，不替代上面的失败注入及错误卡验收，也不能解释历史故障。

## 其他协议的已知边界

另以模拟传输检查五种协议，各注入一个 HTTP 404 和一个 HTTP 200 后的错误帧，共十个样本，未访问供应商。五条路径的会话错误投影都保留了真实的 HTTP 404。流内错误则不同：

- 非 Grok 的 OpenAI 兼容 Chat 样本正确投影了流内限流。
- OpenAI Responses 的限流、Anthropic Messages 的过载、Bedrock Converse 的节流均产生 `provider-error`，但会话投影仍是 `Provider request failed`。
- Gemini 原生流只含顶层 `error`（`RESOURCE_EXHAUSTED`）的样本未产生 `provider-error` 或 `finish`；未验证该样本的最终桌面表现。

这些是流式解码与错误投影的检查结果，不代表对应供应商的线上可用性，也不是对后三类原生错误及 Gemini 的修复。
