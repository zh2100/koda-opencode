# 文本首行修复验收摘要

日期：2026-11-30。对应[实施方案](provider-text-framing-repair-plan.md)和[实施记录](provider-text-framing-repair-results-2026-11-30.md)。

## 结论

**本次文本首行修复及包内 CLI 链路通过；桌面整体验收未完成。** 本文是脱敏的源码验收摘要，不包含安装包、会话数据库、私人配置或原始服务日志；本轮 GitHub 更新不上传安装包，不变更现有 Release。

## 已验证

- 重新解开候选 Windows x64 安装器，核对包内 CLI、桌面资源及进程锁 manifest；运行的 CLI SHA-256 为 `a1d3b47f8118fa98b882dec5237b11b03517a0ef54dd98df65360bfd9f3896cf`。
- 独立 HOME/XDG、合成工程与数据库、本地 HTTP 模拟供应商；无真实模型调用。
- 10 个包内 CLI 场景通过：无首行 → 旧 `[text]` → 无首行、中文、Markdown、括号字面量、CRLF、SSE 网络分片、非法图片决定和假回执。
- 三轮对照的历史正文均为 `Hello!`、`finish: stop`；每轮一次主模型 POST，自动标题请求单独分类。正文不因缺少私有首行而消失。
- 两类负例均为空正文、`finish: error`，提示 `Invalid response framing. No image request was sent.`，不再伪装成供应商请求失败。模拟供应商图片接口请求为零；Core 会话测试另检查工具调用和额度预留为零。
- 普通目录 157 个 integrations，常规供应商详情可查；两个托管 ID 与指向官方域名的别名不可恢复，合成配置哈希不变。
- Core 10 个文件 288 pass／0 fail，LLM 2 个文件 17 pass／0 fail，合计 **305 项定向测试通过**；Core／CLI `bun typecheck`、`git diff --check` 通过。
- 相同成功断言切换到旧包 CLI 后按预期失败：无首行 `Hello!` 得到空正文和 `Provider request failed`。验证断言能够检出原缺陷。

## 边界

- 候选包未签名，未安装、升级或运行 GUI；真实供应商未验收。本次验证不能替代桌面全链路与发布验收。
- 候选包基于已有桌面资源，仅替换修复版 CLI 后封包；不会将其描述为本轮全量前端重建产物。
- 图片意图识别只用于收紧验证，不授予执行权限，也不保证识别任意语言的假交付文字。
- 代理观察到被拒绝的 GitHub 下载连接，不据此宣称全机断网或完全离线。
- 原始证据保留在验收机器的本地工作区，不纳入源码提交。持久回归位于 `packages/core/test/image-response-frame.test.ts`、`session-runner.test.ts` 和录制回放测试。
