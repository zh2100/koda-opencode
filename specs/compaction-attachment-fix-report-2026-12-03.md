# 会话压缩后附件上下文保留修复

日期：2026-12-03

## 问题与根因

用户提交的截图恰好遇到会话压缩时，原实现会将附件序列化成 `[Attached image/png: name]` 等文字。压缩后的模型上下文只加载 checkpoint 及其之后的消息，因此即使 recent 文本保留了附件描述，真实图片也不再进入任务模型请求。原始附件消息仍在持久化历史中，并非被删除。

## 修改

- 压缩 checkpoint 和完成事件增加可选的 `retainedFrom`，记录需保留的原始消息起始序号。
- 当前用户请求包含附件时，保留其完整结构化消息，即使它超过 recent 的文字预算；保留区内更早的附件请求也按原始消息保留。
- 从保留区中首个附件用户消息开始，连同后续 assistant/tool 内容一起加载，避免拆散工具调用和结果。
- 模型上下文先放最新 checkpoint，再放保留的原始消息；排除旧 checkpoint，不重复把原始消息加入 recent 文本。公开历史列表仍按持久化顺序返回。
- 没有新增可摘要内容时，不重复生成空进展摘要。
- 使用既有 JSON 消息存储，不增加 SQL migration。旧 checkpoint 缺少该可选字段时保持原加载方式。
- 已运行 Client 和 legacy JavaScript SDK 生成脚本。legacy SDK 的生成结果同时包含已有接口漂移，已排除无关差异，只保留本次字段对应的生成变化。

## 验证

全部使用仓库内固定 Bun 1.3.14 和隔离 HOME/XDG/APPDATA/TEMP、离线代理环境；未读取安装态配置、密钥、实际会话或截图，未调用真实供应商，未替换或重启运行中的 App/Server。

### 新增回归：6 pass / 0 fail，45 assertions

1. 自动压缩后 PNG/JPEG 附件仍以原始 media 数据进入任务模型请求；继续、再次压缩和投影重放后仍保留。
2. 已分类为 context-overflow 的供应商错误触发恢复压缩后，附件仍保留；继续和重放正常。
3. 超过 recent 文字预算的当前附件请求仍完整保留。
4. 工具调用后的再次压缩保留图片和完整工具调用/结果，工具仅执行一次。
5. 只剩无法进一步压缩的超大附件请求时，不反复摘要。
6. 公开历史顺序不变，撤销附件所属分支并重放后，不重新引入被撤销截图。

使用临时 Bun preload 将 compaction/history/message-updater 替换成 HEAD 的原实现，同一组前三个附件回归为 **0 pass / 3 fail**；失败点是任务请求只剩 checkpoint 用户消息，没有原始附件用户消息。未修改工作区源文件进行 baseline 切换。

### 相关回归与静态检查

- Core：`session-runner`、`session-history`、`session-compaction`、`session-projector`、`session-runner-message`，**233 pass / 0 fail，1077 assertions**（包含上述新增测试）。
- Client：契约身份、Server/Client 生成一致性、DTO 及公开导入边界，**4 pass / 0 fail，30 assertions**。
- Core、Schema、Client、JavaScript SDK：包目录内 `bun typecheck` 全部通过。
- 改动文件 Prettier 检查通过；`git diff --check` 通过。

验证日志位于本地 `.tmp/compaction-image-*.log`，不纳入提交。

## 独立验收

用户要求验收后，重新复核生产差异并扩大隔离验证范围。本阶段仅新增 3 项协议请求体测试，未继续修改生产实现。

### 验收结果：源码与隔离集成验收通过

- 截图专项：**9 pass / 0 fail，93 assertions**。在原先 6 项基础上，补充 OpenAI Chat、OpenAI-compatible Chat 和 OpenAI Responses 的真实协议编码链路。
- 新增协议用例使用合成 1×1 PNG、实际 LLMClient/协议编码器和内存 HTTP 测试传输，不发出网络请求。逐项确认压缩摘要请求不包含图片数据，任务请求包含且仅包含一次原始图片 URI，编码类型分别为 `image_url` / `input_image`；历史重放后继续请求仍包含图片。
- 修改前对照重新验证：原始 3 项规范化请求回归 **0 pass / 3 fail**；新增 3 项协议请求体回归同样 **0 pass / 3 fail**，直接失败于图片 URI 不在任务请求中。两组都使用临时 preload，不切换或覆盖工作区生产源文件。
- 扩大 Core 回归至 11 个文件，覆盖 Session runner、history、compaction、projector、message、prompt、create、coordinator、model 和工具事件/注册：**365 pass / 0 fail，1429 assertions**。
- 三种供应商协议既有回归：**101 pass / 0 fail，174 assertions**。
- Client 契约及导入边界重新运行：**4 pass / 0 fail，30 assertions**。
- 上述三个回归集合合计 **470 pass / 0 fail，1633 assertions**；9 项截图专项已包含在 Core 集合内，不重复计数。
- Core、Schema、Client、JavaScript SDK、Server、Protocol、App 共 7 个包的类型检查通过。
- Client 重新生成后，受检生成输出哈希保持一致；完整差异复核未产生额外生成文件差异。
- Prettier 和 `git diff --check` 通过。

验收日志：本地 `.tmp/compaction-acceptance-*.log`，不纳入提交。没有发现本次修复范围内的阻断项。此结论不等于已安装应用验收、真实视觉模型识别验收或性能基准验收；下面的适用边界仍然有效。

## 边界

- 只修复未来压缩时的结构化附件保留；不自动恢复已经由旧实现生成、且缺少保留序号的 checkpoint。
- 较旧附件仍可能随 recent 窗口推进而被摘要化；这不是永久保留所有历史图片的方案。
- 保留附件并不能让原本超过供应商硬性上下文上限的当前请求变得可接受；无压缩进展时停止重复摘要，而不是保证请求一定成功。
- 本轮不修改 OpenAI Chat 流内错误的 context-overflow 分类，也不证明此前用户遇到的通用流错误一定来自上下文超限。
- 验证到任务模型的规范化请求数据和持久化重放，没有真实供应商视觉识别、安装包或运行中应用验证。
- 验收完成时尚未提交、推送或发布；后续 Git 提交与推送不代表已打包发布或部署。
