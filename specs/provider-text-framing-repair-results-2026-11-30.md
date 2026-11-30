# 普通供应商文本回复修复实施记录（2026-11-30）

对应方案：[provider-text-framing-repair-plan.md](./provider-text-framing-repair-plan.md)。状态：源码修复、定向回归、独立 CLI 和新封包内 CLI 验证完成；未做桌面 GUI/真实供应商验收，未安装、提交、推送或发布。

用户请求后的独立复验见[验收摘要](./provider-text-framing-acceptance-2026-11-30.md)：重新解包后 10 个 CLI 场景通过，重新运行 305 项定向测试通过；相同成功断言在旧包上按预期失败。结论限定为本次文本修复及包内 CLI 链路通过，不替代桌面整体验收。

## 改动

- `packages/core/src/session/runner/image-intent.ts`：普通正文不再必须带 `[text]`；短前缀无法成为保留首行时立即发布缓冲正文，后续内容不再解释成命令；保留旧首行剥离及文本块 ID。新增只用于收紧交付验证的 `strict`，来自绑定的确认状态或对图片交付输入的保守识别；该识别不授予任何图片调用权限。
- 控制分支继续校验载荷、块 ID、正常结束；补上 `[new]` 后夹带正文以及缺少结束事件的拒绝路径。原先阳性测试由模拟器拼出的 `[new]` 加假回执并非合法控制输出，现改为独立的纯决定帧；同块和跨 delta 的夹带假回执另有明确负例，不再静默吞掉后执行。
- `packages/core/src/session/runner/llm.ts`：本地首行校验失败直接经现有助手失败路径发布，不再伪装 `provider-error`；不透传任意上游错误。未修改 `ToolErrorProjection`、公共 HttpApi、数据库或配置。
- `packages/core/test/image-response-frame.test.ts`：新增原样正文、Markdown、括号字面量、CRLF、逐字符分片、即时流出、本地错误和截断决定测试。
- `packages/core/test/session-runner.test.ts`：新增无自动首行的真实适配器录制响应回归、普通输入回归，检查假回执负例的图片调用与额度预留均为零；保留权限、预览确认、重放、有效图片回执等原测试。
- `packages/core/test/fixtures/recordings/session-runner/openai-chat-streams-text.json`：离线更新请求提示并移除旧 `[text]` 响应首行，未连接上游。旧请求体与新提示不匹配曾使录制回放等待超时；同步夹具后完整回放通过。

## 验证

修改前新增的五条普通文本测试：3 fail、2 pass（明确禁图原本绕过图片帧，因此通过），见 `.tmp/koda-frame-red.log`。

修改后：

| 验证 | 结果 | 证据 |
| --- | --- | --- |
| Core 首行、Runner、录制回放、工具事件、工具注册、错误 wire、compaction（7 文件） | 273 pass / 0 fail | `.tmp/koda-frame-final-tests.log` |
| Core 目录、官方供应商与本地快照 | 15 pass / 0 fail | `.tmp/koda-frame-catalog.log` |
| LLM 兼容协议与错误投影（未修改其实现） | 17 pass / 0 fail | `.tmp/koda-frame-llm.log` |
| Core / CLI `bun typecheck` | 均 exit 0 | `.tmp/koda-frame-typecheck.log`、`.tmp/koda-frame-cli-typecheck.log` |
| `git diff --check` | exit 0 | `.tmp/koda-frame-diffcheck.log` |

合计 305 项定向测试通过；不是全仓全量测试。

## 安装包与端到端

本地候选文件（不随源码上传）：`artifacts/koda-text-framing/Koda-desktop-win-x64.exe`，345602766 字节，SHA-256 `2de795fb723b4e1453cf182f5638b25fa9b880daeab55a2cc5a28486af647ffb`，Authenticode `NotSigned`。

本次从旧验收基线的 `win-unpacked` 复制至独立目录，仅替换新编译 CLI 后重新 NSIS 封包（`--prepackaged`），不是重建前端；旧安装包保持不变。重新解开新安装包并验证：

- CLI SHA-256 `a1d3b47f8118fa98b882dec5237b11b03517a0ef54dd98df65360bfd9f3896cf` 与独立构建匹配。
- `app.asar` 仍是 `a1ca52da24120e7c38b6a1d8ff53c8e2e1fb251492e27be72b7854155dedf2d2`；进程锁模块与其 manifest 匹配；同时解出 `windows-fetch-proxy.exe`。
- 使用**新包解出的 CLI**，隔离 HOME/XDG/数据库/工程和回环供应商；标准录制 SSE 的无首行 → 带首行 → 无首行，三次历史正文均为 `Hello!`，`finish: stop`。每个会话主对话仅一次 POST，自动标题单列一次。
- 同包再测非法决定加正文、明确要图但只有假回执：正文为空，`finish: error`，显示 `Invalid response framing. No image request was sent.`，不再显示 `Provider request failed`。单位会话测试另外验证图片工具调用和额度记录都为零。
- 空缓存目录仍为 157 integrations；普通供应商详情可查询；`opencode`、`opencode-go` 及指向官方尾点域名的别名仍不可用；合成历史配置哈希不变。

证据：`.tmp/koda-frame-package.log`、`.tmp/koda-frame-final-hash.log`、`.tmp/koda-frame-embedded.log`；本机复现脚本 `.tmp/koda-frame-embedded.mjs`。持久回归已进入 Core 测试，不依赖临时脚本长期存在。

## 边界与后续

- 图片交付输入的收紧识别不是完备的多语言自然语言分类器。保留已确认任务及中英文常见请求的保护，覆盖教程与程序里的 `render`、`draw a conclusion`、图数据库反例；不能据此宣称任意语言的虚假交付文字都不会显示。但普通文字和该识别本身均不能签发图像回执或调用授权。若要求所有语言的假交付句子一律不可见，仍需显式交付模式等进一步设计。
- 未运行桌面 GUI、未调用真实模型、未读取真实密钥或私人会话；本次只可认定已测 CLI 对话链路修复。网络代理仍观察到 `github.com:443`（隔离环境缺 ripgrep 时下载）；这不是 OpenCode 官方请求，也不是全进程抓包证明。
- 旧 `artifacts/koda-win-final/Koda-desktop-win-x64.exe` 的失败验收记录保留，不因新包成功改写为通过。
