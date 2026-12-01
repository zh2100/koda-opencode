# Grok 模型切换：上游 OpenCode 源码对照

## 范围与固定版本

本次只读取公开上游源码及本仓库源码，使用合成历史和本机模拟供应商；不读取安装态的密钥、配置或会话，不重启应用或服务，不调用真实供应商。

- Koda 对照基线：`073a20fbce`；下文第 1–4 节记录修复前调查，第 5–6 节记录随后实施的修复与验证。
- 上游 dev 快照：`259e7cbb8048ac24677274fa7521cfc7ffbb92e3`（提交时间 2026-11-30T15:33:25Z）。
- 查询 GitHub latest release 得到 `v1.19.6`，固定提交 `f4e363c8295fa90a03dddc451882fffe8fbce357`，发布于 2026-11-17。
- 用户场景：已有 GPT 系列纯文字会话切换至 `grok-4.7` 返回 HTTP 400；空白 Grok 会话可用。尚无失败响应的脱敏正文，不能确认具体拒绝字段。

## 1. 正式版和 dev 的行为必须区分

### 上游正式版 v1.19.6

[模型选择](https://github.com/anomalyco/opencode/blob/f4e363c8295fa90a03dddc451882fffe8fbce357/packages/app/src/context/local.tsx#L301-L338)：`model.set` 调用 `write({ model: item })`，保留 scope 中原先的 variant；`variant.current()` 再根据目标模型的可选档位、agent 配置和该模型的已保存偏好解析。

这段逻辑与 Koda 基本相同。因此，不能声称“上游正式版切模型必定清空档位，Koda 才保留”。

[发送入口](https://github.com/anomalyco/opencode/blob/f4e363c8295fa90a03dddc451882fffe8fbce357/packages/app/src/components/prompt-input/submit.ts#L338-L341) 直接使用：

```ts
const variant = modelSelection.variant.current()
```

Koda 的 `packages/app/src/components/prompt-input/submit.ts:448-461` 则有：

```ts
const variant = modelSelection.variant.current() ?? sessionSelection?.model?.variant
```

**确认的差异**：当当前选择器解析结果为 undefined（如目标模型默认档位、目标不支持旧档位）时，Koda 仍可能把旧会话档位送进 `switchModel`。即使用户明确选择默认档位，这个回退也可能覆盖其意图。这是可独立修复的选择语义问题，但没有失败响应正文，尚不能证明它就是本次 Grok 400 的原因。修复需保留“本地模型不可用时使用完整会话选择”的恢复场景，不能只无条件删除所有会话恢复逻辑。

### 上游当前 dev 快照

[目标模型选择](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/app/src/providers/models/selection.tsx#L647-L697)：

- 相同模型的不同 speed 保留档位。
- 切到另一个模型时，先以 `INHERIT_VARIANT` 解析目标模型自身的偏好/配置。
- 已有 Session 再把解析结果固定为该 Session 的选择，避免其他 Session 的偏好变化影响它。
- [variant.ts](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/app/src/providers/models/variant.ts#L17-L67) 明确区分 inherit、default 和 named。
- [提交快照](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/app/src/composer/submit.ts#L643-L654) 直接读取当前选择器的 variant，不回退到旧会话档位。

这套新状态机不能原样复制到 Koda；其目录、持久化数据结构和提交机制已变化。

## 2. 历史与供应商原生状态的隔离

### 上游正式版

[Core 历史转换](https://github.com/anomalyco/opencode/blob/f4e363c8295fa90a03dddc451882fffe8fbce357/packages/core/src/session/runner/to-llm-message.ts#L70-L104)：

- providerID 和 modelID 同时匹配，才视为同一模型。
- 仅同一模型且 assistant 没有 error 时复用原生推理元数据。
- 切模型后，可读 reasoning 转为普通文本，不携带 GPT 的专属状态。

[旧 Session 路径](https://github.com/anomalyco/opencode/blob/f4e363c8295fa90a03dddc451882fffe8fbce357/packages/opencode/src/session/message-v2.ts#L380-L393) 也把跨模型 reasoning 转为普通文本。

Koda 当前 Core 的 `to-llm-message.ts:220-237` 在该纯文字场景遵循同一规则。不能因为看见历史中存在 OpenAI metadata 就推断这些字段实际发送给了 Grok。

### 上游当前 dev

[Core 历史转换](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/core/src/session/runner/to-llm-message.ts#L148-L226) 进一步处理：

- 失败/中断输出的可重放边界。
- 模型级推理证明与同供应商 hosted-tool 结果的不同作用域。
- 切换后保留可读 reasoning 的类型，但去掉模型级原生状态，由目标协议 adapter 决定如何编码。

[Chat adapter](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/ai/src/protocols/openai-chat.ts#L538-L599) 将 reasoning 与正文分开编码。与正式版/Koda 把跨模型 reasoning 拼入普通文本不同，但该差异本身不是 400 的根因证据。

## 3. 内置 xAI 与自定义中转不是同一路径

上游 dev：

- [内置 xAI](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/ai/src/providers/xai.ts) 同时提供 Responses 与 Chat 路由，默认 model 指向 Responses。
- [OpenAI-compatible](https://github.com/anomalyco/opencode/blob/259e7cbb8048ac24677274fa7521cfc7ffbb92e3/packages/ai/src/providers/openai-compatible.ts) 仍通过 `OpenAICompatibleChat.route`。

Koda 的自定义 compatible 模型经 `SessionRunnerModel.fromCatalogModel` 映射到 `/chat/completions`；与上游 compatible 路径方向一致。不能为解决未知 400，按 `grok` 名称全局改协议、自动重试另一个 endpoint，或全局降低推理档位。

桌面构建链已确认：`electron.vite.config.ts` 的虚拟 Server 导入指向 `packages/opencode/dist/node/node.js`；该构建入口导出 `server/server`，HttpApi 服务器组合 `@opencode-ai/server` handlers 与 Core SessionV2。前端同时保留 v1 协议分支；未通过读取正在运行的安装态确认用户这次请求的实际协商结果。

## 4. 合成 wire 检查

新增调查测试：`packages/core/test/session-grok-switch-wire.test.ts`。

覆盖 GPT 纯文字历史含/不含 reasoning，配合默认、high、xhigh 三种请求选项，共 6 组。测试经过真实本仓库历史转换和协议编码，发送到随机 loopback 端口的模拟供应商，检查：

- 路径为 `/v1/chat/completions`，目标模型为 `grok-4.7`。
- 历史用户/assistant/用户顺序与正文。
- 不发送 GPT encrypted reasoning、OpenAI item ID、previous_response_id 或认证字段到 JSON body。
- 不修改原始合成历史。

注意：模拟供应商返回合成成功 SSE，**不是 xAI/中转的参数校验器**；通过不表示真实供应商接受 high/xhigh，也不表示已复现或修复真实 400。该测试未覆盖前端选择器、实际 Session runner 的全部 system/tools 组合、安装态或真实历史长度。

验证（独立 HOME/XDG，Bun 1.3.14）：

```text
node .tmp\koda-offline-test.mjs core test ./test/session-grok-switch-wire.test.ts ./test/session-runner-message.test.ts ./test/session-runner-model.test.ts --timeout 30000
27 pass / 0 fail / 134 assertions

node .tmp\koda-offline-test.mjs core typecheck
通过

git diff --check
通过
```

## 5. 修复与验证

1. 已确认 Koda 发送入口有上游正式版不存在的旧 variant 回退；dev 也已有更严格的目标模型选择隔离。
2. 现有纯文字历史转换与正式版的关键隔离规则一致，合成 wire 未见 GPT 原生推理状态泄漏。
3. 已实施选择/提交语义修复，但没有真实供应商验证，不能报告真实 Grok HTTP 400 已解决。
4. 要把代码差异落实为此次 HTTP 400 根因，还需要失败响应的脱敏 error.message / error.param / error.code，或可离线确定的供应商规则。另需确认用户对照的 OpenCode 版本、是否使用同一中转/同一模型 ID，而非内置 xAI 与 compatible 两种不同路由。

生产修改：

- `context/local.tsx`：仅 providerID 和 modelID 都相同时保留会话档位；跨模型/供应商清除旧 override，重新解析目标模型的 agent 配置或已保存偏好。循环切换也通过同一个 `model.set` 入口。
- `variant.current()`：明确默认值 `null` 直接返回默认，不再被其他会话更新的模型偏好覆盖。已有 draft 输入选择器已具有此保护，不需要重复改动。
- `prompt-input/submit.ts`：当前模型可用时，尊重当前档位结果，包括默认的 `undefined`。只有当前模型整体缺失时，才同时恢复会话中的模型和档位；v1/v2、普通输入和命令均覆盖。补齐 v1 命令发送时遗漏的 variant。
- 没有按 Grok 名称降档、改路由、重试真实供应商或删除历史，也没有修改公开 Protocol/HttpApi。

回归覆盖：

- `test-browser/local-model-selection.test.tsx`：真实 LocalProvider，合成目录、agent、catalog 和模型偏好；覆盖工作区/已有会话切模型、目标偏好、agent 配置、同模型保留、跨供应商隔离、明确默认、循环切换、无档位模型及会话恢复。
- `prompt-input/submit.test.ts`：新增 20 组 v1/v2 × 普通/命令 × 选择状态的请求断言，保留原有恢复、promoted session 和 injected selection 测试。
- 修复前：LocalProvider 8 项中 5 项失败，submit 49 项中 14 项失败，失败分别显示 xhigh 残留、明确默认被 high 覆盖和命令档位遗漏；修复后通过。

最终验证使用独立 HOME/XDG、禁自动安装及非 loopback 网络代理，不接触安装态：

```text
App test:unit          910 pass / 0 fail
App test:browser       253 pass / 2 skip / 0 fail
App bun typecheck      通过
Core 专项三个测试文件  27 pass / 0 fail
Core bun typecheck     通过
```

浏览器套件两项 skip 为原有 TCP lost-ACK 测试。新测试的持久化替身仅拦截 model-selection key，其他持久化测试仍执行真实实现。

## 6. 生产构建性能对照

修改前记录基线，修改后运行同一个现有 `timeline/prompt-directory-benchmark.spec.ts`。生产 `bun run build` + 独立随机 loopback 端口 preview；Chromium headless shell；单 worker、repeat-each=2，每次 3 次页面导航；合成历史 `TIMELINE_HISTORY_TURNS=24`。不启动真实后端，不重启用户应用或服务。

测量指标为 Session 与 composer 就绪耗时（毫秒）：

| 构建           | 第 1 次原始样本                 | 第 2 次原始样本                 | 合并 6 样本中位数 |
| -------------- | ------------------------------- | ------------------------------- | ----------------- |
| 修改前         | 1848.6718, 1555.4212, 1581.1991 | 1310.9972, 1441.3725, 1491.8736 | 1523.6474         |
| 修改后初测     | 1769.9459, 1476.7349, 1552.7236 | 1702.5262, 1604.3405, 1574.0167 | 1589.1786         |
| 修改后独立复测 | 1856.7255, 1664.2365, 1576.2418 | 1946.4034, 1352.3217, 1561.8210 | 1620.2392         |

前后每轮场景完成检查均为 2 pass。初测同时执行了 Core 验证，故另做无并行验证任务的复测，未丢弃初测结果。最终中位数比基线高约 96.6ms（6.3%）；样本少且离散，不能据此宣称性能无回退或确定修复导致回退，不设置机器相关阈值。本轮未新增渲染订阅或历史扫描，核心修改仅在选择/提交时执行。

原始日志保留在本地 `.tmp/grok-performance-before.log`、`.tmp/grok-performance-after-initial.log`、`.tmp/grok-performance-after.log`。构建有既有 chunk 大小、动态/静态 import 混用及 wasm sourcemap 覆盖警告；构建与测试均成功。

## 7. 独立验收（2026-12-01）

验收结论：**本轮选择/提交语义修复通过离线代码验收；真实供应商 HTTP 400 的端到端关闭条件仍未满足。** 不把两者混为一项通过。

### 审查与补充

- 重新检查工作区差异和模型循环切换、默认档位、会话恢复、草稿 handoff、injected selection、v1 命令与 v2 switchModel 路径。
- 确认 Core `switchModel` 对收到的完整 model ref 发布 `ModelSwitched`，不会在此入口把旧 variant 合并回来；本次无需更改公开 Protocol/HttpApi 或生成客户端。
- 补充三个 LocalProvider 回归：同模型重新选择仍尊重明确默认；延迟会话恢复不覆盖用户切换；草稿 promotion 后保留模型与明确默认。
- 发现默认 App 类型检查不包含 `test-browser`。对新测试额外执行类型检查，修正其 Context 捕获夹具的类型问题。Bun hyperscript 需要延迟 child 才能在 Provider 内捕获 Context，保留该写法并以说明性的 `@ts-expect-error` 标注 Solid 类型未包含的 child accessor；未使用 `any` 或 unchecked cast 绕过。
- 本次验收未改变生产修复逻辑，仅补充测试和记录。

### 本次重新执行的结果

| 检查                                 | 结果                                               | 本地日志                                 |
| ------------------------------------ | -------------------------------------------------- | ---------------------------------------- |
| App `test:unit`                      | 910 pass / 0 fail，3565 assertions                 | `.tmp/grok-acceptance-unit.log`          |
| App `test:browser`                   | 256 pass / 2 个原有 skip / 0 fail，1098 assertions | `.tmp/grok-acceptance-browser.log`       |
| App `bun typecheck`                  | 通过                                               | `.tmp/grok-acceptance-app-types.log`     |
| App 源码及新增浏览器测试额外类型检查 | 通过                                               | `.tmp/grok-acceptance-browser-types.log` |
| Core wire/message/model 三文件       | 27 pass / 0 fail，142 assertions                   | `.tmp/grok-acceptance-core.log`          |
| Core `bun typecheck`                 | 通过                                               | `.tmp/grok-acceptance-core-types.log`    |
| 生产构建 + composer 就绪基准         | 2 pass，单 worker，6 样本                          | `.tmp/grok-performance-acceptance.log`   |
| `git diff --check`                   | 通过；只有工作区 CRLF 转换提示                     | —                                        |

额外类型检查通过从 App 目录执行 `bun typecheck ../../.tmp/grok-acceptance-browser-tsconfig.json`，该临时配置继承 App 配置并包含 `src` 和新增浏览器测试，提供 Bun/Vite 类型。所有命令由同一隔离环境包装器运行。

本轮性能原始样本（ms）：

```text
repeat 0: 1603.5903, 1507.6915, 1521.9814
repeat 1: 1728.0640, 1655.1968, 1582.1226
合并中位数: 1592.85645
相比修改前 1523.6474: +69.20905ms / +4.54%
```

验收基准单独串行执行，没有与其他测试并行。结果与之前修改后两轮的波动范围相近；不能证明性能无回退，也不足以确定修复导致回退。保留全部历史样本，不以新一轮覆盖旧结论。

### 尚未验收的交付边界

- 未访问真实供应商，未读取安装态配置、密钥或会话，未重启/替换用户 App 或 Server。
- 当前浏览器回归验证真实 LocalProvider 逻辑和模拟提交请求；生产浏览器基准验证就绪场景，不等于真实 UI 模型切换与供应商联调。
- 若要关闭用户实际 HTTP 400，需要经授权在修复版本使用同一中转、同一模型 ID 的合成会话进行端到端验证，并在仍失败时提供脱敏的 `error.message` / `error.param` / `error.code`。
- 上述独立验收完成时尚未提交、推送、打包或发布；验收不代表已安装版本生效。后续本地安装包构建见第 8 节。

## 8. Windows 本地测试安装包

按用户要求清除可重新生成的旧构建物，重新构建原生锁模块、Core 服务端、CLI、桌面主进程和界面，并生成包含 GDAL 的 Windows x64 NSIS 安装包。保留依赖、工具下载缓存及 GDAL vendor 源，未安装或启动桌面包，未替换当前运行的 Koda。

- 版本：`1.1.0`，`prod` 通道的本地未签名测试构建；并非 GitHub 上已发布的同版本包。
- 路径：`packages/desktop/dist/Koda-desktop-win-x64.exe`。
- 大小：345632308 bytes。
- SHA-256：`6f94f0bafc2fbb7bd92ad0f0090701015232168bf57bf59db1ef813506f4d42a`。
- NSIS 外层及内部压缩包完整性校验通过，1804 个桌面输出文件与包内内容逐个一致；renderer sourcemap 确认包含当前两处生产修复源码。
- 从安装包解出的 CLI 版本与原生锁模块 staging/复用/锁定/释放检查通过，检查使用隔离临时目录，不访问安装态配置或会话。
- 构建日志：`.tmp/grok-installer-native.log`、`.tmp/grok-installer-build.log`、`.tmp/grok-installer-package.log`；校验记录：`.tmp/grok-installer-result.json`、`.tmp/grok-installer-lock-check.log`。
- 安装包、校验临时目录和日志不加入源码提交；真实供应商 HTTP 400 仍待用户安装测试确认。
