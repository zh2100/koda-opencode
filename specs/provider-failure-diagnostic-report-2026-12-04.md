# 供应商失败安全诊断与流内超限恢复修复

日期：2026-12-04

## 结论

本轮修复了两个问题：

1. 普通任务或压缩摘要请求失败后，仅有通用错误摘要，无法持久化区分失败阶段、错误分类和安全错误码。
2. OpenAI Chat / OpenAI-compatible Chat 的流内上下文超限错误没有明确分类，不能进入既有的一次压缩恢复流程。

源码与本轮相关隔离回归通过。扩大检查中曾发现 SDK-next 有一项既有失败，后续已按用户要求完成根因调查和修复：单条消息查询有意返回持久化 `seq`，但旧测试要求与可能省略 `seq` 的 context 消息完全相等。现已修正精确预期，并新增非连续序号回归；SDK-next 全套 **6 pass / 0 fail，23 assertions**。本次未修改该接口的生产行为，仍不代表整个仓库所有测试均已运行。

验收时尚未提交、推送、打包、部署或重启 App/Server。运行中的应用尚不包含本轮改动。

## 调查边界

此前对目标会话的只读调查发现，历史失败同时包含请求初始化失败、普通供应商请求失败和无效响应；部分失败远离压缩边界。旧事件没有保存流内错误码，不能补回这些证据，也不能将历史通用错误统一归因于压缩、余额、网络或上下文超限。

本轮回归只使用合成请求、合成 SSE 和隔离数据库，不读取实际会话、截图或凭据，不修改运行中的数据库，不调用真实供应商。测试通过离线代理阻断外部访问；部分扩大测试尝试下载 ripgrep，被代理拒绝，该告警不等于已访问真实供应商，也不是 SDK-next `seq` 断言失败的依据。

## 实现

### 独立持久化诊断

- 新增 `SessionEvent.ProviderFailed`，事件类型为 `session.next.provider.failed`，持久化版本为 `session.next.provider.failed.1`。
- 诊断为独立 durable 事件，不生成用户、助手或工具正文；message updater 明确忽略该事件。
- 普通任务和压缩摘要分别记录 `purpose: "task" | "compaction"`。
- 每次 provider turn 生成本地 UUID 作为 `requestID`，同时传入 `LLM.request.id`；不复制供应商 headers 中的远端 request ID。
- 每个请求只记录首个失败。流内错误之后又发生传输失败时，不重复记录同一请求。
- 在超限恢复拦截之前记录任务失败，因此恢复成功的任务仍保留失败证据；摘要请求的失败单独记录。
- 摘要流错误、传输错误和空/纯空白摘要均记录诊断。空摘要归类为 `decode`，不只留下压缩开始事件。
- 保留既有 `Step.Failed` 固定安全摘要和旧历史兼容，不修改 SQL 结构，不增加 migration。

### 安全字段

只逐字段构造以下内容：

- `purpose`：任务或压缩摘要。
- `requestID`：本地生成的 UUID。
- `protocol`：固定协议白名单，未知协议省略。
- `category`：既有固定安全摘要对应的类别，无法识别时为 `unknown`。
- `code`：固定错误码白名单，未知、私密或数字错误码省略。
- `classification`：仅允许明确的 `context-overflow`。
- `status`：仅允许整数 HTTP 400～599。

不保存原始供应商错误消息、HTTP body、URL、headers、请求内容、图片、provider metadata 或远端 request ID。HTTP body 仅在内存中通过 Effect JSON schema 解码以提取允许的 `code` / `type`；持久化对象不携带 body。

错误码白名单：`context_length_exceeded`、`model_context_window_exceeded`、`insufficient_quota`、`rate_limit_exceeded`、`content_filter`、`content_policy_violation`、`invalid_api_key`、`invalid_request_error`、`server_error`。

协议白名单：`openai-chat`、`openai-compatible-chat`、`openai-responses`、`anthropic-messages`、`gemini`、`bedrock-converse`。

### 流内超限分类

- Chat 和 Compatible Chat 使用实际协议解码，支持明确超限 `code` / `type`，以及既有上下文超限文案识别。
- 共享流错误类别判定：额度不足、限流和内容策略优先；这些明确类别不会因文案包含上下文超限措辞而被误判为可恢复超限。
- Responses 同步保留安全错误码，并使用相同的额度、限流、策略优先级。
- 不新增无条件重试，不改变每个 provider turn 仅一次 `llm.stream(request)` 的约束；仅沿用既有超限后的一次压缩/恢复，摘要失败时停止。

## 新增与调整的验证

- Chat / Compatible Chat：超限 code、type、字符串错误，额度/限流/策略优先级，以及未知或数字 code；每个解码用例仅一次 POST。
- Responses：安全错误码、类别和未知私密 code 不外泄。
- 安全投影：原始 message、metadata、body、headers、URL 和远端 request ID 不进入诊断；坏 JSON 和未知 code 被安全忽略；旧错误 schema 保持有效。
- Core 真实解码链路：任务流内超限 → 一次摘要 → 恢复任务成功，共 3 次 POST；诊断持久化与投影重放一致，正文不出现诊断事件。
- 摘要流错误、传输错误、空摘要：任务与摘要各有独立 purpose / UUID，无额外重试。
- 非压缩任务：重复流错误后传输失败仍只有一次请求和一条安全诊断。
- Promise / Effect Client：全局事件流、会话事件流和历史接口均能保留/解码诊断；Effect 时间字段和 durable 元数据正常。
- 公共事件清单：明确断言新事件同时存在于 latest 与 durable 清单。

## 隔离回归结果

所有测试从包目录运行，使用本地 Bun 1.3.14，隔离 HOME/XDG/APPDATA/LOCALAPPDATA/TEMP，并禁止自动安装、默认插件及外部供应商访问。

| 范围                                                                                                                                          | 结果                        | assertions |
| --------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------- | ---------- |
| Core：runner、compaction、history、projector、message、tool error wire、recorded、prompt、coordinator、tool events、tool registry，共 11 文件 | 370 pass / 0 fail           | 1729       |
| LLM 全套，共 33 文件                                                                                                                          | 381 pass / 30 skip / 0 fail | 912        |
| Core event 与 legacy schema 兼容，共 2 文件                                                                                                   | 46 pass / 0 fail            | 78         |
| Schema 全套，共 8 文件                                                                                                                        | 27 pass / 0 fail            | 93         |
| Client 全套，共 5 文件                                                                                                                        | 27 pass / 0 fail            | 134        |
| Protocol 全套，共 1 文件                                                                                                                      | 2 pass / 0 fail             | 2          |
| Server pending/remove，共 2 文件                                                                                                              | 2 pass / 0 fail             | 14         |
| 上述集合合计                                                                                                                                  | 855 pass / 30 skip / 0 fail | 2962       |

上述计数不包含后续修复后通过的 SDK-next 集合，也不重复计算专项测试。加入 SDK-next 后累计 **861 pass / 30 skip / 0 fail，2985 assertions**。Core 首轮使用默认 5 秒超时，coordinator 的 synchronous self-waking 用例曾超时；使用 30 秒超时重新运行上述完整 11 文件集合后通过。LLM 跳过的 30 项录制测试未补充执行，不代表真实供应商验收。

### HEAD 对照

通过临时 Bun preload 加载 `git show HEAD:<file>` 内容，不切换分支，不覆盖工作区生产源码。Git 安全目录仅通过单次命令 `-c safe.directory=D:/opencode` 配置，不修改全局 Git 配置。已核实加载日志和对照事件清单：HEAD 为 62/92/37，且不存在 `session.next.provider.failed`；当前实现为 63/93/38。

1. 两项真实 Chat / Compatible Chat 超限恢复专项在 HEAD 生产实现上为 **0 pass / 2 fail**，都失败于预期 3 次 POST、实际 1 次；当前实现两项通过。
2. SDK-next 扩大测试为 **4 pass / 1 fail，18 assertions**。失败测试 `embedded client uses the real router and handlers` 的消息对象多出 `seq: 1`。将本轮生产改动替换为 HEAD 后，该测试仍为 **0 pass / 1 fail**，同样失败于该 `seq` 差异。
3. Schema 原有事件清单测试在 HEAD 上也为 **0 pass / 2 fail**：固定数量仍期望 60，实际已为 62，固定切片位置也已失效。本轮更新当前数量，并通过定位 `PartDelta` 检查兼容序列，避免继续依赖固定索引。

临时 preload 的堆栈源码摘录可能展示工作区当前行文本；判定依据为实际 Expected/Received 和明确的 HEAD 加载日志，而非摘录行中的当前数字。

## SDK-next 既有失败的后续根因与修复

用户要求继续查因并修复后，追踪了 `SessionV2.message` → `SessionStore.message` 与 `SessionV2.context` → `SessionStore.context` → `SessionHistory.load` 两条读取链路：

- `56423a2d89` 为 `SessionMessage.Base` 增加可选 `seq`，并在单条消息读取时用数据库 `row.seq` 补齐；这是既有的有效接口行为，而非本轮供应商诊断引入的额外字段。
- active context 的历史加载仍只解码正文、ID 与类型，不保证附带 `seq`。公开 Schema 将该字段声明为可选，两条接口均符合契约。
- SDK-next 旧断言来自更早提交，直接比较 `message` 与 `modelMessage`，未随单条消息增加序号同步更新。不能为让断言通过而删除生产序号，也不必改变模型 context 的数据构造。

修复仅涉及 `packages/sdk-next/test/embedded.test.ts`：

1. 将原断言改为严格比较 `{ ...modelMessage, seq: 1 }`，保留对完整消息内容的校验，不改成宽松的局部匹配。
2. 新增真实内存路由/处理器回归：切换模型 → admit-only prompt → 切换 agent。三条 durable 事件序号为 `1、2、3`，其中 admission 不进入 context，单条消息查询必须分别返回 `seq: 1` 和 `seq: 3`，证明序号来自持久化事件而不是消息数组下标。
3. 用临时 preload 只在内存中移除 `SessionStore.message` 的 `seq: row.seq`，同一新增回归为 **0 pass / 1 fail**，精确失败于缺少 `seq: 1` / `seq: 3`；恢复实际实现后通过。没有覆盖工作区生产源码。

验证：SDK-next 全套 **6 pass / 0 fail，23 assertions**（包括导入/打包边界），包目录 `bun typecheck` 通过；Prettier 与 `git diff --check` 通过。离线 ripgrep 下载阻断告警仍会出现，但不再有测试失败。本项没有公共 Protocol / Server HttpApi 或生成产物变化，无须再次生成 Client / SDK。

日志：`.tmp/sdk-seq-tests.log`、`.tmp/sdk-seq-types.log`、`.tmp/sdk-seq-regression-control.log`。均不纳入提交。此前 HEAD 对照失败记录保留作为调查过程，不再表示当前工作区仍有该失败。

## 类型、生成与格式

- Schema、LLM、Core、Protocol、Server、Client、sdk-next、legacy JavaScript SDK、App 共 9 个包均在包目录执行 `bun typecheck`，全部通过。
- 已按仓库要求运行 Client `bun run generate`，未手工修改 `src/generated` / `src/generated-effect`。再次生成后，两组输出的归一化 SHA-256 均保持一致。
- 已运行 legacy SDK `packages/sdk/js/script/build.ts`。完整生成结果混有 HEAD 中已有接口漂移，例如 `session.next.request.failed`、`session.next.image.edit.result` 和其他 SDK 接口变化；审阅后排除无关差异，仅保留新诊断事件及相关联合类型。
- legacy SDK 再次完整生成的类型和 SDK 文件与上一轮完整生成快照一致；再次应用已审阅的诊断专属差异后，`packages/sdk/js/src` 全目录哈希与生成前相同。
- legacy SDK 的结论是“完整输出稳定，审阅后的本轮差异稳定”，不是“直接执行生成脚本相对 HEAD 没有其他漂移”。
- 变更 TypeScript 文件的 Prettier 检查通过；`git diff --check` 通过。

本地日志与对照脚本位于 `.tmp/provider-diag-*`，不纳入提交。主要最终日志：`provider-diag-core-final.log`、`provider-diag-llm-final.log`、`provider-diag-*-types-final.log`、`provider-diag-generation-stability.json`、`provider-diag-sdk-baseline.log`、`provider-diag-schema-baseline-final.log`、`provider-diag-recovery-baseline.log`。

## 用户要求后的重新验收（2026-12-04）

**结论：本轮源码与隔离回归验收通过，未发现阻断项；不是已安装 App 或发布验收。** 本次重新审阅完整生产差异、测试及生成差异后，重跑了以下集合，而非仅沿用前次日志：

| 重新运行范围                                          | 结果                            | assertions |
| ----------------------------------------------------- | ------------------------------- | ---------- |
| Core 上述 11 文件 + event / legacy schema，共 13 文件 | 416 pass / 0 fail               | 1807       |
| LLM 全套，共 33 文件                                  | 381 pass / 30 skip / 0 fail     | 912        |
| Schema 全套，共 8 文件                                | 27 pass / 0 fail                | 93         |
| Client 全套，共 5 文件                                | 27 pass / 0 fail                | 134        |
| Protocol 全套，共 1 文件                              | 2 pass / 0 fail                 | 2          |
| Server pending / remove，共 2 文件                    | 2 pass / 0 fail                 | 14         |
| SDK-next 全套，共 2 文件                              | 6 pass / 0 fail                 | 23         |
| 合计，共 64 文件                                      | **861 pass / 30 skip / 0 fail** | **2985**   |

额外验收项：

- 9 包类型检查重新全部通过，所有变更 TypeScript 文件的 Prettier 检查通过。
- Client 再生成前后两组输出哈希一致。legacy SDK 完整输出与先前完整快照一致；应用同一份已审阅诊断专属差异后，全目录哈希一致。既有无关接口漂移仍按上节说明保留为限制，不宣称完整生成相对 HEAD 无漂移。
- 再次核对 SDK-next 公开可选 `seq` 与实际两条读取路径；修复保留完整消息精确断言，未修改接口生产行为。
- 再次执行序号反向对照：内存移除 `row.seq` 后 **0 pass / 1 fail**，精确缺少序号；不加载该 preload 后同一专项 **1 pass / 0 fail**。
- 再次执行 Chat / Compatible Chat 的 HEAD 反向对照：**0 pass / 2 fail**，均为应有 3 次请求、实际仅 1 次；当前生产实现同一专项 **2 pass / 0 fail**。这些预期失败为回归有效性证明，不计入上表，也未覆盖工作区生产文件。
- 复核诊断逐字段构造、协议/错误码/状态范围白名单、本地请求 UUID、失败去重、摘要失败停止、正文隔离及重放兼容；未新增无条件重试或保存原始供应商 body / headers / message。
- 最终 Prettier 和 `git diff --check` 通过；验收过程没有追加生产代码修改，仅更新本报告。未提交、推送、打包、部署或重启服务，未读取真实配置凭据或真实会话，未调用真实供应商。

本次日志：`.tmp/provider-acceptance-*-tests.log`、`.tmp/provider-acceptance-types-format.log`、`.tmp/provider-acceptance-generation.log`、`.tmp/provider-acceptance-control-seq.log`、`.tmp/provider-acceptance-control-overflow-head.log`、`.tmp/provider-acceptance-seq-positive.log`、`.tmp/provider-acceptance-overflow-positive.log`。专项重复运行不重复计入合计；日志与临时脚本不纳入提交。

保留边界：30 项录制测试跳过，离线 ripgrep 下载告警不阻断回归；未运行整个仓库测试，未做真实供应商、已安装 App 或发布验证。

## 不作出的保证

- 无法补回旧通用失败事件中从未保存的错误码；本次不能确定此前每次失败的真实原因。
- 本轮新增的是安全持久化诊断与必要分类，不是保存原始网络抓包，也没有新增诊断展示 UI。
- 不保证供应商正确报告错误码，不保证所有未知供应商错误都能分类，不保证图片或原始请求超过供应商硬上限时一定恢复成功。
- 未运行整个仓库所有包的全部测试；SDK-next 的既有失败已完成修复并通过全套复验，但不能据此宣称整个仓库测试全绿。
- 未进行真实模型调用、已安装 App 验收、性能基准或发布验证；源码测试通过不代表用户当前运行的程序已修复。
