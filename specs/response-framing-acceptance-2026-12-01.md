# 普通会话 response framing 修复验收

日期：2026-12-01

## 结论

本次 framing 缺陷的源码级验收通过。修正图片编辑测试后，同一组 16 个文件连续两次在同进程合并运行，每次均为 **384 pass / 0 fail / 1,729 assertions**。Core 类型检查、Prettier 和 `git diff --check` 通过。此结论不等同于完整 Core、桌面安装包或真实供应商验收。

### 图片编辑时钟测试：原保留项已关闭

首次验收时，按文件运行 384 项全部通过（1,727 个断言），合并运行则两次均为 383 pass / 1 fail。最小复现只需同进程先运行 `does not cut off a progressing image response at 240 seconds` 再运行 `masked edit response: success`：旧测试 1 pass / 1 fail。

旧夹具的 JSON 正文为 126 字节，按 32 字节分成 4 块，每隔 60 秒投递一块，故第 240 秒已收到完整响应。此时断言 fiber 尚未完成，实际是在与后续异步图片校验竞争；先前的测试已加载图片解码依赖时，收到成功回执是合法结果。修复仅修改 `packages/core/test/image-edit.test.ts`：显式投递 5 块，断言第 240 秒已投递 4 块且请求仍在进行，第 300 秒投递第 5 块并得到正确回执。保留 120 秒空闲、600 秒总时限及单次请求断言，未放宽生产超时策略。

最小复现修复后 2 pass / 0 fail，图片编辑文件独立运行 3 pass / 0 fail。修复前后最小复现、独立运行和两次合并运行的日志分别为 `.tmp/image-edit-clock-red.log`、`.tmp/image-edit-clock-green.log`、`.tmp/image-edit-clock-cold.log`、`.tmp/image-edit-clock-combined-1.log`、`.tmp/image-edit-clock-combined-2.log`。

## 验收对象

- 基线 HEAD：`ee67e973ce426b68274251ab9c0373dc3f2e1a9f`。
- Bun：`1.3.14`（本地固定版本）。
- 生产改动：`packages/core/src/session/runner/llm.ts`。
- 测试改动：`packages/core/test/session-runner.test.ts`。
- 生产文件 SHA256：`4071166f33126535e54af1115a600bb60094817452450b416b8cbbaf84313b49`。
- 测试文件 SHA256：`e06ddcfa3ce5f11ebb2d55ac57b5ccdf4c1a07f69cc64d2a95e1ab874c2f4da6`。

普通任务在 `read`、`grep`、`glob`、`list` 后续轮次中原先因 `planning` 存在而被切换到严格图片格式校验，导致正常无格式文字被拒绝。修复把原始任务的 `strict` 状态随进程内 `Inventory` 传递，不再把检查工具调用视作图片交付要求。

没有修改持久化 Schema、公开 Protocol / HttpApi、图片授权、额度预留、供应商配置、模型降档策略或前端。没有增加模型调用或自动重试。

## 独立验收矩阵

本次修复共含 26 项定向用例，其中最初修复已有 10 项，本次验收补充 16 项：

| 场景                                                                       | 数量 | 修复后 | 检查内容                                                                                       |
| -------------------------------------------------------------------------- | ---: | ------ | ---------------------------------------------------------------------------------------------- |
| 四类文件检查工具，各一轮和两轮                                             |    8 | 通过   | 普通中文正文完整保存，正常结束，无图片预留和澄清问题                                           |
| OpenAI Chat / OpenAI-compatible Chat × 一轮/两轮 × 纯文字/分块 `[text]` 头 |    8 | 通过   | 实际请求编码、SSE 解码、工具执行与历史回传，正文一致，会话重放一致，图片工具零调用、零额度预留 |
| 检查工具后返回 `[new]` / `[edit]` / `[clarify]` / `[preview]`              |    4 | 通过   | 工具输出不能产生独立生图授权，无图片调用、额度预留或澄清问题                                   |
| 明确图片请求，一轮/两轮，带或不带合法文字头                                |    4 | 通过   | 无格式假回执仍拒绝，合法文字说明可正常结束，无额度预留                                         |
| 新 `steer` 从图片改文字、从文字改图片                                      |    2 | 通过   | 新输入接管校验状态，并在后续检查轮次中保持正确模式                                             |

协议测试使用真实 `LLMClient`、协议编码器和 SSE 解码器，HTTP 层由 `dynamicResponse` 提供合成响应，不是对真实供应商的调用；本次没有宣称这些用例是线上联调。

### 未修复对照

在 `.tmp` 下建立隔离源码副本，复制当前测试，用 `git show HEAD:packages/core/src/session/runner/llm.ts` 替换副本中的 runner；主工作区生产文件未被临时回退。

- 同一组 26 项定向用例：基线 **13 pass / 13 fail**；修复后 **26 pass / 0 fail / 184 assertions**。
- 13 项失败为：四类工具的 8 项普通续答、两种协议各一轮/两轮的 4 项无格式续答、图片任务切换到文字的 1 项。
- 失败均呈现普通正文被拦截及 `Invalid response framing. No image request was sent.`，证明用例能检出原缺陷。
- 基线合并扩展回归：370 pass / 14 fail；其中 13 项为上述缺陷，另 1 项为同样的图片编辑虚拟时钟断言失败。

## 扩展回归（按文件独立进程）

| 文件（`packages/core/test/`）            |  通过数 |
| ---------------------------------------- | ------: |
| `image-response-frame.test.ts`           |      25 |
| `session-runner.test.ts`                 |     201 |
| `session-runner-recorded.test.ts`        |       1 |
| `session-runner-tool-events.test.ts`     |      13 |
| `session-runner-tool-registry.test.ts`   |      18 |
| `session-compaction.test.ts`             |       3 |
| `image-generation-authorization.test.ts` |      18 |
| `image-tool-permission.test.ts`          |       4 |
| `image-generation.test.ts`               |      27 |
| `tool-image-generation.test.ts`          |      13 |
| `session-runner-message.test.ts`         |       8 |
| `session-runner-model.test.ts`           |      13 |
| `session-grok-switch-wire.test.ts`       |       6 |
| `image-generation-settings.test.ts`      |      24 |
| `image-edit.test.ts`                     |       3 |
| `image-edit-publication.test.ts`         |       7 |
| **合计**                                 | **384** |

运行入口为 `.tmp/response-framing-acceptance-per-file.mjs`，依次调用隔离 helper，从 `packages/core` 执行每个测试文件；没有从仓库根目录运行包测试。Core `bun typecheck` 也从包目录运行。

## 证据

以下为本地诊断文件，不是发布附件：

- `.tmp/response-framing-acceptance-focused.log`
- `.tmp/response-framing-acceptance-baseline.mjs`
- `.tmp/response-framing-acceptance-baseline.json`
- `.tmp/response-framing-acceptance-baseline.log`
- `.tmp/response-framing-acceptance-baseline-extended.json`
- `.tmp/response-framing-acceptance-baseline-extended.log`
- `.tmp/response-framing-acceptance-regression.log`
- `.tmp/response-framing-acceptance-regression-serial.log`
- `.tmp/response-framing-acceptance-image-edit-single.log`
- `.tmp/response-framing-acceptance-per-file.mjs`
- `.tmp/response-framing-acceptance-per-file/summary.json` 及逐文件日志
- `.tmp/response-framing-acceptance-typecheck.log`
- `.tmp/response-framing-acceptance-format.log`
- `.tmp/response-framing-acceptance-manifest.json`（源码及主要证据 SHA256）

## 安全边界和交付状态

- 使用独立 HOME / XDG / APPDATA / TEMP、内存数据库及合成 fixture，禁用默认插件、模型抓取和 watcher；测试环境清除继承的凭据，代理指向不可用本地地址。
- 未读取安装态配置、密钥或会话；未调用真实图片供应商；未重启用户 App / Server。
- 本次仅对目标路径和相关 16 个测试文件验收，没有运行完整 Core 测试集，也没有桌面 UI 手工验收、生产性能基准或真实模型联调。
- 本次交付仅更新源码、回归测试及验收报告，不发布桌面下载或更新包；当前安装程序不会因源码更新而自动获得修复。
