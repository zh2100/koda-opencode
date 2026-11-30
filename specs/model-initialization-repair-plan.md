# 模型初始化与 PDF 附件请求失败修复实施方案

更新日期：2026-11-27。状态：**核心修复已实施，相关隔离回归与生产 UI 对照通过；完整验收矩阵尚未全部覆盖，候选桌面包及真实供应商验收未执行，不代表发布放行。** 实施与验证记录见第十一节；前文诊断记录保留其当时的证据边界。

## 一、目标与证据边界

修复位置服务可用早于内置模型目录首次发布的竞态，同时保留其他本地模型初始化失败的分类，避免不同原因继续被压成同一条模型不可用提示。

一并修复 PDF 在本地原生协议适配中被错误送入图片限定校验、无法生成文件输入的问题。**用户已确认模型与接入支持 PDF；不得把本地适配缺口写成供应商不支持 PDF。** 初始化修复与附件修复分别验收，不能互相替代。

用户已确认上游正常，本方案仅处理本地路径，不进行供应商探测、换 Key 或上游请求重试。查阅公开协议资料不等于向用户供应商发送请求。

### 1.1 当前判断

| 原因                             | 已有证据                                                                                                      | 实施处置                                               |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------ |
| 首次目录初始化未完成             | 使用真实插件和模型解析实现复现；历史长空闲后失败再恢复的模式吻合                                              | 优先修复位置级就绪屏障                                 |
| 系统凭证瞬时不可读               | 隔离注入读取失败后复现相同错误；恢复读取后同配置成功                                                          | 保留失败阶段、错误类别及安全终态；不认定历史已经发生   |
| 创建回执签名文件不可用           | 临时环境移除文件后，在读取目标 Key 前失败；恢复文件后成功                                                     | 必做分类与回归；只读解析与回执校验耦合另行审查         |
| 新旧凭证、供应商身份或缓存不一致 | 当前引用及实体绑定一致；正常轮换 Key 对照成功，未复现沿用旧 Key                                               | 保持现有引用规则，补回归，不进行凭证迁移或清理         |
| 正常锁竞争等待超时               | 最近 8 条错误在可见用户消息后约 36–308 毫秒出现，不符合约 5 分钟完整锁等待                                    | 降低优先级；锁的立即失败及文件 I/O 异常仍需分类        |
| PDF 原生文件适配缺失             | 真实模型映射、历史转换、prepare/stream 对照均在本地返回 `InvalidRequest`；纯文本及图片成功、HTTP 边界调用为 0 | 必做 Chat/Responses 原生文件序列化及错误分类，见第十节 |

**已验证多个失效机制，不等于历史故障已被证实为多原因叠加。** 目录查找失败会在凭证读取之前结束，不能推定同一轮还发生了凭证错误。没有历史原始 cause 和位置缓存回收日志，不能唯一归因。PDF 机制已确定性复现，但当前数据库未定位到用户所述 PDF 失败轮次，不宣称已捕获运行桌面的该轮原始 cause。

### 1.2 现场只读核对

- 目标模型 `custom:gpt:gpt-6.1-sol` 的 `family=gpt`；供应商、目录实体绑定一致，无目标隔离记录或重复实体。
- 目标系统凭证可读取，文件存储没有同一引用，因此当前不存在该引用下的系统/文件双份竞争。
- 两轮各 12 次读取全部成功、非空，各轮内值一致；短时抽样不能排除历史瞬时故障。
- 旧 `auth.json` 与数据库按 `leidiandonghua`/`gpt` 标识未查到对应凭证；不是所有旧凭证均不存在的证明。
- 两条无当前供应商引用的文件记录最后修改于 11 月 14 日。代码按指定引用读取，不遍历选择任意旧 Key；不应据此删除它们。
- 当前有 3 条创建回执，其中目标供应商 1 条；签名文件存在、格式有效。这不是历史可读性或回执 HMAC 已核验的证明。
- 未发现准备事务日志或匹配的暂存文件。
- 相关源码与已记录的发布提交对应文件无差异，不构成运行二进制来源的独立证明。

## 二、范围与不变量

### 2.1 本次必做

1. 首次批次发布完成后，runner 才能选择 Agent、初始化系统上下文或判定模型可用性；首轮必须使用已发布的权限、提示与步数设置。
2. 保留初始化、目录、凭证、回执及锁相关的安全错误分类，不继续把全部 `RelayAuth` 失败转换为 `ModelUnavailableError`。
3. 增加脱敏阶段日志和确定性回归测试。
4. 保持新旧存储优先级、供应商实体校验和现有事务恢复语义。
5. 对支持 PDF 的接入补齐原生文件输入，保持文件字节与历史语义；不以禁止 PDF、仅改提示或默认提取文本代替功能修复。

### 2.2 不包含或禁止

- 不更改上游地址、Key、默认模型或 variant；不扫描旧凭证猜测替代 Key。
- 不增加明文凭证副本，不自动重存 Key，不自动删除遗留引用。
- 不通过固定延时、延长 60 分钟缓存或供应商请求重试掩盖竞态。
- 不新增或重放 `session_input`，不重新接单，不以新的 wake 补偿模型初始化失败；已有 prompt admission 与 runner 调度语义不变。
- 不桥接 legacy prompt loop；每个 provider turn 仍保留一个显式 `llm.stream(request)`。
- 不修改图片编辑功能、历史消息、凭证或用户数据库。
- 不重启现用服务，不安装桌面包，不提交、推送或发布；这些需要另行安排。

## 三、位置级首次初始化就绪屏障

### 3.1 所有权与装配

新增位置级内部服务，暂名 `PluginStartup`，状态为初始化中、就绪或失败。使用 Effect v4 共享完成信号；具体 API 以仓库现用源码为准。

- 与位置服务实例同作用域；回收重建时创建新信号，不复用旧实例的就绪状态。
- 多会话等待同一初始化任务，不重复启动插件。
- 等待者取消或超时不取消共享初始化任务；任务仍由位置作用域持有。
- 不反向依赖 `SessionRunnerModel`；插件初始化内部不得等待自身就绪，防止循环依赖。
- LayerNode 显式提供信号及其生产者；独立嵌入、测试 Layer 也必须声明初始化策略，不能只装配等待者而遗漏生产者。

### 3.2 完成边界

```text
位置级内置插件初始化任务
  → 执行外层 State.batch
  → 完成 materialize 和模型目录发布
  → 标记首次初始化就绪
```

必须在整个外层批次成功返回后完成信号。`PluginV2.wait("leidiandonghua")` 的注册完成早于批次发布，不能替代这一边界；目录非空也不是就绪条件，空目录可能是合法配置。

任务失败时完成失败信号；覆盖普通失败、defect 和作用域中断，确保无悬空等待，并保留正常取消语义。不得将部分目录发布视为成功。

### 3.3 Runner 首次读取、模型解析与成熟目录

当前 `runner/llm.ts` 先 `agents.select(session.agent)`，再用该结果初始化 Context Epoch，随后才调用 `models.resolve(session)`。`AgentV2.select` 可以在空状态下返回没有 `info` 的选择；只在模型解析处等待，不能修正已选的 Agent 或已写入的上下文。实施顺序如下：

1. 校验 Session 的 Location 后、首次 `agents.select` **之前**等待位置级信号。等待中不生成 Context Epoch，不读取 Agent 的系统提示、步数或权限作为兜底，不启动标题任务或主请求。
2. 放行后用已发布的 Agent 执行原有流程。保留首次 Context Epoch 初始化与输入提升的现有顺序：不能为了前移屏障，把用户消息提前提升到新基线之前，导致首轮历史漏掉该消息。
3. `SessionRunnerModel.resolve` 在模型选择、variant、API 或凭证解析前也检查**同一信号**，保护直接调用者。已就绪时立即通过，不启动第二项任务或第二轮计时；纯映射函数不等待。

- 就绪后查询不到模型才返回真正的 `ModelUnavailableError`。
- 首次就绪后快速通过；成熟目录重载沿用原子旧快照，不重新关闭屏障，不产生新空窗。
- 不在全局服务构建中反向等待位置服务，不改变进程级与位置级的既有边界。

### 3.4 有界等待

本轮取值为 **30 秒／等待者**，不是插件任务本身的超时，也不是供应商请求超时。没有找到可直接复用的位置首次插件发布超时契约，因此这是本地交互保护的工程默认值，不宣称源于冷启动 p99 或 Windows 首装时长统计。

选择依据：等待对象包括配置与插件装配、整个外层批次物化，不能以一次目录查找的毫秒级耗时作为期限；同时首条输入必须在有限时间内显示终态，不能套用凭证锁的长等待预算或让用户无限等待。30 秒为本地初始化留出余量，并与迟到就绪后“仅新输入可正常执行、失败轮不自动重放”的策略配套。测试用可控时钟验证期限与取消边界，不以真实等待或放大测试期限作为取值依据。后续如独立候选包慢机冷启动数据表明不足，应单独调整此交互预算，而不是增加模型请求重试；目前没有足够数据证明它适用于所有设备。

- 区分 `startup-failed` 与 `startup-timeout`。
- 超时只结束本次等待，不将共享状态标为失败；后台随后完成时，后续请求可以正常解析。
- 不重提交 prompt、不自动重试 provider 请求。
- 首次插件任务永久失败与单个等待者超时不同，不在本次修复中隐式重启初始化任务。

### 3.5 默认模型与显式模型的失败终态

`runner/llm.ts` 现有模型失败处理在 `!session.model` 时直接返回；屏障前移后，早期失败也不会经过该处理。**失败发布的唯一责任方是 runner，不是共享初始化任务，也不是每个模型解析调用者。**

- 对 `startup-failed`、`startup-timeout` 以及就绪后真正的默认模型缺失，分别记录安全类别。对有待处理用户输入的失败轮，按本次正常调度边界只提升原本有资格的输入一次，再持久化一个与该轮用户消息可关联、刷新后仍可见的失败终态。已提升的不重复提升；队列中尚未轮到的仍待处理。无需先写一个空 Agent 的 Context Epoch。共享任务后来就绪不能自动重放该轮。
- 允许失败发生在尚无 Agent 或模型身份时。优先复用能表达这一情况的持久事件与 UI 投影；不能为调用 `failAssistant` 伪造默认模型、Agent 或供应商。若现有事件必须携带已选模型且无适用的其他终态，**先评审最小事件与投影变更**（见第六节），不能用仅写日志或静默返回代替。已有发布器与早期失败处理互斥；取消和作用域中断沿用取消语义，不再追加启动失败。

## 四、本地凭证错误分类与脱敏诊断

### 4.1 保留真实失败边界

当前 `SessionRunnerModel` 将 `RelayAuth.resolve` 的所有错误映射为 `ModelUnavailableError`，应改为内部可区分的凭证解析错误。检查 `runner/llm.ts` 的失败处理，确保安全终态、错误转换和发布次数保持正确。

至少区分以下阶段；类别只来源于明确的结构化分支，不从原始异常消息中猜测：

| 阶段                        | 必须能区分的情况                             |
| --------------------------- | -------------------------------------------- |
| `startup`                   | 首次初始化失败、本次等待超时                 |
| `catalog-lookup`            | 就绪后模型缺失、禁用或被过滤                 |
| `variant` / `api`           | variant 无效、接口类型或必需配置不支持       |
| `auth-lock` / `secret-lock` | 锁超时、安全诊断 reason、立即获取失败        |
| `preparing-recovery`        | 准备事务读取或恢复失败                       |
| `auth-config`               | 供应商缺失、引用缺失、配置读取或结构校验失败 |
| `receipt-key`               | 创建回执签名文件缺失、读取失败或结构无效     |
| `system-secret`             | 系统读取不可用、明确缺失或空值               |
| `file-fallback`             | 同引用回退命中、缺失、读取或结构校验失败     |

保留现有业务错误码兼容性时，可通过内部类型及安全阶段补充诊断；不要仅为日志改变公共错误结构。不得先将原因压成通用错误，再试图从结果反推阶段。

### 4.2 系统与文件存储语义

```text
当前供应商 keyRef
  → 系统同 ref 的非空结果优先
  → 否则读取文件同 ref
  → 无可用结果时保留缺失/不可读等原有安全语义
```

- 系统故障而文件同引用有效时，仍按现有策略回退；诊断能区分回退成功与解析失败。
- 不回退到 unified、其他供应商或未引用记录。
- 不新增凭证缓存；正常轮换后继续读取当前引用。
- 本次不引入对系统凭证的盲目循环重试。若以后需要本地读取重试，应单独设计时间预算、取消和错误可重试性，且不能重试模型请求。
- 分类调整不能改变锁顺序、恢复动作、活跃引用保护、原子写入或清理语义。

### 4.3 日志安全

采用白名单结构化字段：阶段、类别、耗时、结果、必要的会话/模型/供应商关联标识及安全 lock reason。初始化只记录一次完成或失败；重复错误应避免日志洪泛。

禁止记录 Key、Token、密码、Authorization、完整 URL、keyRef、凭证摘要、配置/请求正文、会话文本、附件正文/Base64/本地路径/原始文件名或未经筛选的原始异常对象。不要把原始 cause 整体挂入最终日志对象。

公共提示可以暂时保持兼容，但内部分类必须可追踪到同一轮失败。脱敏分类不含秘密值，可测试；不能依赖线上抓取密钥证明读取来源。

## 五、创建回执签名依赖：独立审查项

当前 `RelayAuth.read` 在存在 `creationReceipts` 时要求签名文件可读；`capture/resolve` 也走该 read，因此未读取目标 Key 就可能失败。

本次必须完成该分支的明确分类、测试和安全终态处理。是否解耦只读凭证解析与创建回执密钥依赖，需要单独的设计结论：

1. 列明签名密钥在创建、精确重试、恢复、启动校验、读取及删除路径中的职责。
2. 评估把不同操作的校验入口分开的可行性，证明不会削弱回执所有权、指纹匹配、实体绑定和防重放要求。
3. 若不能证明安全，保持失败关闭并给出明确类别，不强行解耦；在验收记录中标注“已改善诊断，依赖仍保留”。
4. 严禁自动重新生成已有回执的签名密钥、忽略回执或绕过完整性检查来消除报错。

这一机制尚未确证参与历史故障，不应按已发生的数据损坏执行修复或迁移。

## 六、预计变更位置

| 区域                                                                | 变更                                                 |
| ------------------------------------------------------------------- | ---------------------------------------------------- |
| 新增位置级启动状态模块及 LayerNode                                  | 共享状态、有界等待、作用域生命周期                   |
| `packages/core/src/plugin/internal.ts`                              | 外层初始化批次成功/失败驱动状态                      |
| `packages/core/src/session/runner/model.ts`                         | 等待首次发布，保留本地凭证错误类别                   |
| `packages/core/src/session/runner/llm.ts`                           | Agent 首读前等待，同一失败轮只发布一个安全终态       |
| `packages/core/src/relay-auth.ts`                                   | 为锁、恢复、配置、回执及读取边界保留分类             |
| `packages/core/src/relay-secret-store.ts`                           | 保留系统/文件同引用结果分类，不改优先级              |
| Core 相关测试及必要的独立夹具                                       | 确定性启动、故障注入、并发及生命周期                 |
| `packages/llm/src/protocols/openai-chat.ts` / `openai-responses.ts` | 用户内容 Schema 与 PDF 文件 lowering                 |
| `packages/llm/src/protocols/shared.ts` 及必要的媒体工具模块         | PDF 校验复用、编码与预算，不放宽图片/工具结果限制    |
| `packages/llm/src/tool-error-projection.ts` 及 Core 失败发布路径    | 区分本地附件构造失败与真实供应商失败                 |
| App/Session UI 附件提交及相关测试                                   | 保留 MIME/名称/字节，必要时增加国际化安全提示        |
| LLM 协议与 Core 消息/模型回归                                       | PDF 原生字段、历史继续、失败前零请求及成功时单次传输 |

优先保持公共 Schema/Protocol/HttpApi 不变。若实施确认必须改变公共 Protocol 或 Server HttpApi，先补充评审，再从 `packages/client` 执行 `bun run generate`，不得手改生成目录。依赖方向保持仓库既有约束。

## 七、回归与完成标准

### 7.1 确定性启动及生命周期

- 暂停首次批次发布，解析必须等待而非报模型缺失；放行后同配置成功。不靠 sleep 碰窗口。
- 真实 runner 首轮使用非默认 Agent，设置可辨识的系统提示、步数和限制性工具权限。暂停发布时断言尚未写 Context Epoch、尚未调用模型；放行后检查实际请求中的系统提示、受限工具不可用、步数约束生效，且首条用户消息恰好出现一次。另测直接调用 `SessionRunnerModel.resolve` 也会等待。
- 同位置多个会话共用一次初始化；不同位置不互相阻塞。
- 取消单个等待者不影响其他等待者和初始化任务。
- 初始化失败、defect、作用域销毁均无悬空等待；超时后后台仍可完成。
- 空目录就绪后正常拒绝不存在的模型，不误判为仍在启动。
- 用隔离作用域和可控时钟或测试期限验证回收重建；不修改生产 60 分钟配置，不等待真实一小时。
- 成熟目录重载期间和之后均可解析，首次就绪状态不回退。

### 7.2 凭证、回执与身份

- 目录就绪且 `hasKey=true`，系统读取失败、文件无副本：必须分类为凭证故障而非模型缺失。
- 恢复系统读取后同配置成功；系统明确缺失、空值和不可读按既有语义分类。
- 系统失败但文件同引用有效：回退成功；其他旧引用即使存在也不得被选中。
- 系统/文件同引用同时存在：系统非空结果优先；不改变存储策略。
- 创建回执签名文件缺失、无效和读权限失败：明确 `receipt-key`；目标 Key 不变，断言失败前未调用系统凭证读取。
- 无创建回执的合法配置保持正常；已有回执的精确重试与冲突拒绝不能退化。
- Key 轮换、清除、供应商删除重建、实体绑定冲突：不沿用旧引用，不误配其他供应商，不绕过校验。
- 准备事务恢复、暂存清理和锁的立即失败使用隔离 fixture 验证；保留正常竞争最终成功与取消的测试。

### 7.3 Session 与安全性

- 初始化等待或主模型解析失败发生在标题任务之前：隔离传输的主请求、该轮标题请求均为 0。附件 lowering 失败的不同计数口径见 10.4。
- 以显式模型、未指定模型为两列，分别注入启动失败和单等待者超时；再单测就绪后没有默认模型。经 admission → runner → 事件回放断言：本轮输入只接收、提升一次，只有一个可见失败终态，分类正确，不残留“等待中”，不伪造模型。超时后放行不重放失败轮；另行发送的新输入能正常使用已就绪位置。含后续 queue 的用例验证未轮到的输入不被该失败吞掉或提前提升。
- 放行后每个 provider turn 仍只有原有一次 `llm.stream(request)`；不得对同一轮隐式重发。
- 不新增输入、不重复失败事件，不破坏 admission、steer/queue 或 runner 调度语义。
- 真正模型缺失、禁用、variant/API 不支持仍正常拒绝；不静默切模型或降档。
- 使用合成敏感值验证日志中没有秘密值、请求/配置内容或原始异常对象；同时断言安全阶段分类存在。

### 7.4 执行环境与验收门槛

- 测试使用独立 HOME/数据库、临时 `Global.data`、虚拟系统凭证适配器；显式禁止网络及附带下载。
- 先用指定 Bun 1.3.14 运行新增专项和相关回归，Bun 1.4.3 为兼容性补充。测试从包目录运行。
- 从 `packages/core` 和涉及修改的 `packages/llm`、`packages/app`、`packages/session-ui` 包执行 `bun typecheck`，不直接运行 `tsc`；执行对应格式检查和 `git diff --check`。若修改 Session/时间线实现，遵守 App 的生产性能基线与对照要求。
- 依赖注入只替换系统凭证等外部边界，目录、凭证解析及错误包装使用真实实现；不使用用户实际 Key 或改写全局对象。
- 逐项记录通过、失败、未覆盖及原因；诊断复现测试通过不能当作修复回归通过。

完成标准：首条请求不因目录未发布误判；支持 PDF 的接入能生成正确原生文件输入，历史 PDF 不再触发错误的图片校验；本地失败可定位且有限时间结束；不改变真实不可用模型的拒绝行为、安全校验或供应商调用次数。

## 八、实施顺序与放行

1. 将诊断用例整理为包内正式、确定性回归，先记录修复前失败。
2. 先确认无模型身份时的持久终态能否表达，再把位置级屏障接到 runner 的 Agent 首读及独立模型解析入口；验证 Context Epoch、输入提升与首轮历史顺序。
3. 接入唯一失败发布路径，完成默认/显式模型终态矩阵、本地凭证分类及脱敏日志回归。
4. 完成回执依赖设计审查；若解耦没有充分证明，本次保留安全校验并记录限制。
5. 按第十节完成 PDF 原生文件 Schema、lowering、文件预算与安全错误映射；与初始化屏障独立验证，不自动换路由或调用 Files API。
6. 完成并发、凭证轮换、恢复、回收重建、PDF/图片/纯文本与历史继续、零请求及日志脱敏矩阵。
7. 汇总代码与测试证据后，再安排独立候选包冷启动、长空闲恢复与 PDF 附件链路验收，不触碰现用服务。真实供应商功能验收若需要请求，须另行获得授权并记录调用数，当前隔离测试不能替代。

**本方案完成不等于发布放行，也不宣称历史其他原因已被彻底排除。** 桌面候选包验收、提交与发布均另行授权；图片编辑功能的独立发布阻塞不因本方案完成而解除。

## 九、已有诊断证据（本地文件，非修复验收）

以下 `.tmp` 文件只在当前工作区存在，可能不随文档分发；关键结论已摘要于本文。若进入 PR，另行整理可复现夹具及脱敏证据，不将临时目录整体提交。

- [启动竞态诊断](../.tmp/model-init-diagnosis.md)：真实启动与成熟目录重载对照；Bun 1.3.14/1.4.3 各 1 pass、0 fail、6 项断言。
- [凭证一致性核对](../.tmp/model-init-credential-diagnosis.md)：当前引用、存储来源和模型归属。
- [额外本地路径诊断](../.tmp/model-init-extra-local-diagnosis.md)：系统读取失败、回执文件依赖及正常轮换对照；两套 Bun 各 1 pass、0 fail、17 项断言。
- `.tmp/model-init-credential-failure-bun1314.txt`、`.tmp/model-init-credential-failure-bun143.txt`：最终隔离测试输出。
- `.tmp/model-init-local-extra-audit-result.txt`：当前元数据、第二轮读取抽样及历史失败时序。
- [PDF 附件本地诊断](../.tmp/pdf-provider-diagnosis.md)：本地图片限定校验与错误投影，补充完整链路证据。
- `.tmp/pdf-lowering-bun1314.txt`、`.tmp/pdf-lowering-bun143.txt`：最初 LLM prepare 对照，两套 Bun 各 1 pass、0 fail、3 项断言。
- `.tmp/pdf-request-chain-bun1314.txt`、`.tmp/pdf-request-chain-bun143.txt`：真实模型映射、消息归一化、历史转换和 stream 前置失败对照，两套 Bun 各 2 pass、0 fail、22 项断言；HTTP 边界调用为 0。
- `.tmp/pdf-request-chain-diagnostic.test.ts`：完整链路诊断用例归档，内容保留原包相对路径；复跑须先恢复到 `packages/core/test/.tmp-pdf-request-chain.test.ts`，从 Core 包运行，完成后只删除该临时用例。实施时转为正式回归，不从仓库根运行或整体提交 `.tmp`。

上述测试不是完整 UI/SessionRunner 端到端复现，也未捕获历史原始 cause。隔离测试注入故障只证明机制存在，不能证明现场曾发生同样的注入条件。

## 十、PDF 附件请求失败：原因及必做实施项

### 10.1 已确认的本地原因

当前问题不是“模型不能读 PDF”，而是**本地路由的用户内容 Schema 和 lowering 没有 PDF 文件分支**，且错误投影掩盖了失败发生在传输之前。

| 边界               | 代码与已核对行为                                                                                                                                                                                                                                                                                 |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 输入框接受附件     | `packages/session-ui/src/v2/components/prompt-input/attachments.ts` 的 `attachmentMime` 明确接受 `application/pdf`，并可从 `.pdf` 回退识别；附件沿用 `type: "image"` 的 UI 容器，但保留真实 `mime`，不等于已改成图片 MIME                                                                        |
| 提交时恢复文件数据 | `packages/app/src/components/prompt-input/submit.ts` 的 `sendFollowupDraft` 调用 `blobDataUrl(attachment.blob, attachment.mime)`；`build-request-parts.ts` 生成 file part；`toPromptInput` 传入 URI 和名称；`draft-store.ts` 构成真实 MIME 的 Base64 data URL，不把 `blob:` 预览地址直接发给模型 |
| 服务端解析 MIME    | `packages/core/src/session.ts` 的 `resolvePrompt` 从 data URL 提取 MIME，或按文件路径推导；当前 `PromptInput.FileAttachment` 没有单独的 MIME 字段，不能因为 `toPromptInput` 未传 mime 就认定它被丢失                                                                                             |
| 历史归一化         | `runner/to-llm-message.ts` 的 `normalizeDocumentAttachments` 处理 Office/文本提取，但 PDF 不在该集合；PDF 原样保留，`toLLMMessages` 转成 `mediaType: "application/pdf"`，保留数据与名称。对原生 PDF 来说保留文件是正确方向，不应简单把 PDF 加到文本提取列表                                      |
| 实际本地路由映射   | `runner/model.ts` 的 `fromCatalogModel` 将 `@ai-sdk/openai-compatible` 映射到 `OpenAICompatibleChat.route`，将 `@ai-sdk/openai` 映射到 `OpenAIResponses.route`；这里的包名是映射依据，不能假定会执行 AI SDK 自己的文件转换                                                                       |
| Chat 拒绝点        | `openai-compatible-chat.ts` 复用 `OpenAIChat.protocol`；`openai-chat.ts` 的 `OpenAIChatUserContent` 只有 text/image_url，`lowerMedia` 只向 `validateMedia` 提供 `IMAGE_MIMES`                                                                                                                    |
| Responses 拒绝点   | `openai-responses.ts` 的用户输入内容没有 `input_file`；`lowerUserContent` 同样只用 `IMAGE_MIMES` 并生成 `input_image`                                                                                                                                                                            |
| 在 HTTP 前失败     | `shared.ts` 的 `validateMedia` 先检查支持集合，PDF 立即返回 `InvalidRequest`，早于 Base64 校验；`route/client.ts` 的 `compile` 先做 lowering/Schema 验证，再进入传输，因此不能把此次机制认定为 Key、网络或上游返回错误                                                                           |
| 提示误导           | `tool-error-projection.ts` 的 `assistant` 把 `InvalidRequest` 落入 `Provider request failed` 默认分支，丢失了本地附件构造失败这一层含义                                                                                                                                                          |

**只往支持 MIME 集合加入 PDF 不足以修复。** 必须同时增加文件内容 Schema 和原生文件序列化；否则会继续校验失败，或把 PDF 错误生成 image_url/input_image。

### 10.2 补强隔离证据与现场限制

2026-11-27 新增诊断使用真实 `ModelV2.Info`、`SessionRunnerModel.fromCatalogModel`、`SessionMessage.User`、`normalizeDocumentAttachments`、`toLLMMessages`、`LLMClient.prepare/stream` 和错误投影。模型元数据明确声明 `input: ["text", "image", "pdf"]`；不启用插件、目录服务、RelayAuth 或真实凭证解析。

| 对照                         | Chat-compatible                    | Responses                          |
| ---------------------------- | ---------------------------------- | ---------------------------------- |
| 同模型纯文本 prepare         | 成功                               | 成功                               |
| 同模型合成 PNG prepare       | 成功                               | 成功                               |
| 合成 PDF 归一化/历史转换     | MIME、名称、data URL 保持          | MIME、名称、data URL 保持          |
| PDF prepare                  | 本地 `InvalidRequest`              | 本地 `InvalidRequest`              |
| PDF stream                   | 同样失败，隔离 HTTP 适配器调用数 0 | 同样失败，隔离 HTTP 适配器调用数 0 |
| 历史仍含 PDF，当前只发纯文本 | 同样 `InvalidRequest`              | 同样 `InvalidRequest`              |

两套 Bun 各 **2 pass / 0 fail / 22 expect()**，是修复前机制验证，不是修复已通过。测试仅用最小合成 PDF 头尾字节及合成图片，未验证供应商 PDF 内容解析；HTTP 外部边界由包内既有适配器替换，不进行实际传输，未读用户 PDF 正文、配置或数据库。

由此确认：即使目录声明支持 PDF、模型映射已成功，当前本地 lowering 仍会拒绝 PDF；无需目录初始化竞态或凭证异常就足以触发错误。只要 PDF 仍在选入上下文的历史中，下一轮不再添加附件也可能继续失败；这不意味着所有纯文本轮次都会失败，也不应通过删除用户历史来规避。

此前只读现场核对显示目标模型走 `aisdk/@ai-sdk/openai-compatible`，但并非本次 PDF 轮次的路由追踪。当前数据库未找到包含 `application/pdf` 的 user 消息，同名失败只保留通用错误；可能尚未定位到对应会话或存储路径，不能据此声称 PDF 从未发送。关键协议文件与已知发布提交一致仍不等于运行二进制来源证明；当前历史转换文件还有独立图片编辑的既有工作区变更。本轮未修改这些生产文件。

### 10.3 原生文件输入实施契约

以用户已确认的 PDF 能力为前提，优先恢复现有接入的原生文件能力，不默认 OCR/提取文本，也不要求切模型或协议。参考 [OpenAI 文件输入文档](https://developers.openai.com/api/docs/guides/file-inputs) 与 [官方 Chat SDK 文件类型](https://github.com/openai/openai-node/blob/master/src/resources/chat/completions/completions.ts)；公开契约用于字段依据，不证明任意兼容服务拥有所有相同能力。

1. **Chat/compatible：**为用户内容增加 `type: "file"` 分支，文件内包含 `filename` 与 `file_data`，按已配置接入契约传递 `data:application/pdf;base64,...`。图片继续使用 `image_url`。保持文本/图片/文件顺序和模型/variant/endpoint；不自动切 `/responses`。兼容服务如有明确差异，在既有提供方配置/协议边界表达，不能让所有复用 Chat 的提供方都被推定支持 PDF。
2. **Responses：**增加 `type: "input_file"`，使用顶层 `filename` 与 `file_data`；不能把 Chat 的嵌套 `file` 对象直接复用。图片仍为 `input_image`。不借此扩大为所有 Office 文件原生发送，现有文本提取策略保持不变。
3. **共用校验但分离媒体能力：**复用 Base64 规范性、MIME/data URL 一致性及资源预算；PDF 必须显式分支。不得全局把 PDF 加入 `IMAGE_MIMES`，不得意外放宽 tool result、图片编辑或其他协议的媒体限制。保留现有单项编码 28 MiB、解码 20 MiB 限制；新增的含 PDF 请求聚合预算见下文，不是供应商公布的额度。
4. **数据来源：**先支持当前上传路径的 data URL 和内部明确支持的字节/Base64 形态；名称缺省时使用中性的 `.pdf` 文件名，发送时仅使用 basename，不泄漏本地路径。不把 `blob:`、`file:`、HTTP URL 当 Base64 直接发出。对于已有本地文件引用，按既有权限与 Location 文件读取边界做有界解析；无法证明权限时明确拒绝，不在协议层任意读盘或联网抓取。
5. **不新增有状态上传流程：**本次默认内联文件，不调用 Files API、不维护 file_id 缓存、不增加额外供应商请求。后续若需上传/引用机制，必须另行设计授权、作用域、保留期、删除与重试语义；不与此次缺失分支混在一起。
6. **能力边界：**区分模型能力声明、接入协议能力、本地实现能力。不能因旧目录未填 `pdf` 就新增一刀切拒绝，也不能把声明 `pdf` 当作降低编码/大小检查的理由。如何解释旧元数据须沿用既有兼容策略并补测试；支持接入必须实际可用，真不支持时给明确提示。LLM 包不得反向依赖 Core/Server 目录。
7. **错误分类与隐私：**增加内部 `request-lowering`/`attachment-validation` 阶段及安全类别，如文件类型不匹配、编码无效、预算超限、来源不可解析、协议未实现；明确区分本地构造失败和已发出的供应商响应/传输失败。不直接显示 `InvalidRequest.message` 或原始 cause（可能含文件名或内容）；不要将所有 `InvalidRequest` 不加区分改称附件错误。公共文案变更需专门评审兼容性；App/Session UI 使用 i18n，不硬编码新可见文案。安全日志仅含 route/protocol、类型枚举、数量、大小及阶段，不记录文件名、路径、内容或 Base64。

**含 PDF 的主请求预算（本次实施取值）。** 只对实际选入至少一个原生 PDF 的 Chat/Responses 主请求增加以下限制；无 PDF 的既有纯文本、图片请求不因此增加限制。`1 MiB = 1,048,576` 字节，等于限额可通过，超出即在本地拒绝，不拆包、截断或重试。

| 检查点                         | 上限与计量口径                                                                                                                                                                                                                                                                                                                                                                       |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 历史选择后、协议展开前         | 对本轮及选入历史里将要内联发送的所有用户 PDF 和图片，累计**解码字节 ≤ 20 MiB**、**Base64 负载字节 ≤ 28 MiB**。取现有单项上限作为整轮上限，避免多文件把同一预算成倍放大；同一文件出现两次按两次计，未选入历史不计。编码累计不含 data URL 前缀；字节输入按 `4 × ceil(n / 3)` 计算，Base64 输入按长度及有效填充计算解码长度。先做长度预检，再做逐项规范性校验，不先解码全部文件再求和。 |
| 最终请求体构建后、交给 HTTP 前 | **JSON 正文 UTF-8 ≤ 32 MiB**。这是本地保护值：在编码上限外预留 4 MiB 给 JSON 结构和其他内容；正文包含系统与历史文本、文件名、data URL 前缀、工具定义及最终请求选项，不计 HTTP 头。按实际发送的序列化正文计数，不能用字符数、附件估值或压缩后大小替代；避免仅为计数再拷贝一份完整正文。                                                                                               |

### 10.4 必做回归与验收

- **协议精确字段：**Chat/compatible 生成 `file.file_data`、Responses 生成 `input_file.file_data`；解码后逐字节等于合成 PDF，名称符合契约，JSON Schema 编码后字段仍存在。断言 PDF 未进入 image_url/input_image、未变成纯文本、未重复包裹 data URL；纯文本和图片负载保持原状。
- **完整局部链路：**从合成 File/Blob、UI MIME 识别和 data URL、请求 parts、Prompt MIME 解析、消息投影到模型映射/LLM prepare，覆盖 `.PDF`、缺 MIME、空名称、中文名称、图文 PDF 多附件与顺序。UI 路径可使用浏览器合成文件，不能读取用户文档。
- **历史与恢复：**本轮 PDF、历史 PDF 后续纯文本、工具后继续、切换到另一支持 PDF 的模型、刷新/草稿恢复后发送，均保持文件内容。明确不支持的目标路由安全拒绝但不删除或改写历史。不让独立 `image-edit-result` 混入模型请求。
- **坏输入与资源：**无效/非规范 Base64、声明 MIME 与 data URL 不符、空文件、超编码/解码/多文件总预算、未解析 blob/file/URL 及权限拒绝，均在传输前失败。对加密/损坏 PDF 不静默改文本或空文件；本地做哪些轻量校验与上游负责的内容解析须明确，不能把仅头尾合成字节通过当作真实 PDF 内容可读的证明。
- **预算边界：**构造单项均合法的历史 PDF＋本轮图片，累计解码字节恰等于 20 MiB 时通过，再加 1 字节即本地拒绝。移除该历史项后按实际所选历史重新计量。用多字节文本构造已序列化正文恰好 32 MiB／多 1 字节的对照。编码累计按每项独立 Base64 填充计算，补小预算夹具覆盖恰达限与超限，不为触发编码分支放宽生产解码上限。所有超限用例断言主请求传输为 0。
- **网络次数按用途分账：**计数点是隔离 HTTP 执行边界，区分主轮 `llm.stream` 与 `SessionTitle` 的 `llm.generate`，不按 URL 猜测（两者可用同一模型）。纯协议用例无标题任务：本地拒绝时主请求 0；有效 PDF＋一次成功合成响应时主请求 1，字节正确且响应解析成功。每个主轮仍只显式调用一次 `llm.stream`，不扩大传输重试。
- **完整 runner 计数对照：**新建可生成标题的根会话，首轮为非空文字＋能进入历史但在协议校验失败的 PDF，给标题一次成功的合成响应。等待标题任务完成后断言主请求 0、标题请求 1，标题只含原有标题输入而无附件；再以已命名会话对照，两者均为 0。有效 PDF 在相同条件下主请求为 1，标题计数与同条件纯文本对照一致。不为得到“全局零请求”关闭标题功能或移动其调度，不新增输入或 wake。这里只验证隔离传输，实际外网调用始终为 0。
- **安全与回归：**所有新增日志/错误提示用合成秘密及附件内容断言无泄漏；共享 Chat 的其他提供方、非 PDF 媒体拒绝、工具返回文件、Office/文本提取与图片编辑均按原契约运行。
- **候选包：**离线 UI→独立测试服务→合成传输验收先行；冷启动就绪与成熟目录分别携带 PDF 验收。运行桌面的对应故障仍需独立、安全的阶段证据或候选包确认，不通过重启现用服务取证。未授权真实上游请求时，报告必须保留“未做真实供应商 PDF 内容解析验收”。

仅更新文档或把错误提示变清楚，不能算 PDF 功能修复完成；仅修好 PDF，也不能算首次模型初始化竞态完成。

## 十一、实施与隔离验证记录（2026-11-27）

### 11.1 实施结果与不变量

- 新增 `packages/core/src/plugin/startup.ts`，位置级共享 Deferred，由真实插件初始化的**整个外层 `State.batch` 退出**完成。成功不可回退；普通失败、defect 和中断完成失败信号。30 秒期限只约束等待者，取消或超时不取消位置初始化。
- runner 在首次选择 Agent 和写 Context Epoch 前等待，独立 `SessionRunnerModel.resolve` 等待同一信号。成功路径仍先建立基线再提升输入；失败路径只提升本次合资格输入，不伪造 Agent 或模型。
- 新增持久 `request-failed` 消息及 `session.next.request.failed` 事件，包含关联用户消息 ID 和安全类别，由 runner 唯一发布。消息回放、App reducer 和时间线支持去重与刷新恢复，不把该终态送入模型上下文。无新输入时，即使失败之后还有 Agent 切换消息，显式 resume 也不重放失败轮。
- `Relay.AuthError` 不再统一压成模型不可用；凭证、回执、锁、恢复及文件读取保留结构化阶段。失败日志只记录会话 ID、类别和安全阶段，不输出原始 cause。未更改引用优先级、事务恢复、实体绑定、轮换或清理策略。
- Chat/compatible 使用 `file.file_data`，Responses 使用 `input_file.file_data`，保留原始 PDF 字节与顺序。只扩展 user PDF 分支，没有把 PDF 加入全局 `IMAGE_MIMES`，没有调用 Files API 或默认提取 PDF 文本。新增含 PDF 请求的聚合预算和最终 overlay 后 JSON UTF-8 预算，等于上限通过，超出本地拒绝。
- 公共消息/事件 Schema 因无模型身份终态而扩展；已在 `packages/client` 执行正规 `bun run generate`，日志为 `.tmp/repair-client-generate.txt`，未手改生成客户端。
- 未更改目标模型、variant、供应商地址或默认选择；未重启现用 App/server、安装桌面包、调用真实供应商、改写真实配置/凭证/数据库或提交、推送、发布。隔离测试的 HTTP 计数不等于实际外网调用；本轮修复回归未发出真实供应商请求。

### 11.2 自动化结果与复跑入口

以下测试均从对应包目录运行；表中的组合互有重叠，**不得相加作为独立覆盖总量**。默认专项测试使用工作区临时 Bun 1.3.14，系统 Bun 1.4.3 仅作补充；typecheck 使用各包 `bun typecheck`。

| 验证                                                                           | 最新结果                                | 当前工作区原始日志                                                             |
| ------------------------------------------------------------------------------ | --------------------------------------- | ------------------------------------------------------------------------------ |
| Core：runner、启动信号、真实插件物化、recorded runner、scheduled task          | 179 pass / 0 fail / 792 expect，5 文件  | `.tmp/repair-core-regression.txt`                                              |
| Core：凭证、恢复、取消、删除重放、目录生命周期、模型映射、消息转换、历史和投影 | 152 pass / 0 fail / 756 expect，11 文件 | `.tmp/repair-core-boundaries.txt`                                              |
| LLM：PDF、Chat、Responses、compatible Chat、工具错误投影                       | 128 pass / 0 fail / 259 expect，5 文件  | `.tmp/repair-llm-regression.txt`                                               |
| App：reducer、timeline rows、附件、request parts、submit                       | 71 pass / 0 fail / 231 expect，5 文件   | `.tmp/repair-app-regression.txt`                                               |
| 系统 Bun 1.4.3：启动信号、真实插件物化、runner                                 | 169 pass / 0 fail / 693 expect，3 文件  | `.tmp/repair-core-bun143.txt`                                                  |
| 系统 Bun 1.4.3：PDF 专项                                                       | 28 pass / 0 fail / 88 expect，1 文件    | `.tmp/repair-pdf-bun143.txt`                                                   |
| 生产构建 Chromium：失败终态、SSE 重复、刷新水合、语言与方向                    | 4 passed，单 worker                     | `.tmp/repair-ui-terminal.txt`                                                  |
| Core、LLM、App、Session UI、Schema、Protocol、Client、Server 类型检查          | 各包通过                                | `.tmp/repair-{core,llm,app,session-ui,schema,protocol,client,server}-type.txt` |
| 浏览器专项类型检查                                                             | 通过                                    | `.tmp/repair-ui-terminal-type.txt`                                             |

主要复跑命令如下。以下路径按 Windows cmd 和各包工作目录书写，不从仓库根运行测试：

```cmd
rem packages/core
bun typecheck
..\..\.tmp\bun-1.3.14\bun-windows-x64\bun.exe test test/session-runner.test.ts test/plugin-startup.test.ts test/plugin-model-startup.test.ts test/session-runner-recorded.test.ts test/scheduled-task-wire.test.ts
..\..\.tmp\bun-1.3.14\bun-windows-x64\bun.exe test test/relay-auth.test.ts test/relay-secret-store.test.ts test/relay-secret-boundaries.test.ts test/relay-secret-lifecycle.test.ts test/relay-auth-delete-replay.test.ts test/relay-plugin-recovery.test.ts test/relay-catalog-plugin-lifecycle.test.ts test/session-runner-model.test.ts test/session-runner-message.test.ts test/session-history.test.ts test/session-projector.test.ts

rem packages/llm
bun typecheck
..\..\.tmp\bun-1.3.14\bun-windows-x64\bun.exe test test/pdf.test.ts test/provider/openai-chat.test.ts test/provider/openai-responses.test.ts test/provider/openai-compatible-chat.test.ts test/tool-error-projection.test.ts

rem packages/app
bun typecheck
..\..\.tmp\bun-1.3.14\bun-windows-x64\bun.exe test src/context/server-session-v2-reducer.test.ts src/pages/session/timeline/rows-current.test.ts src/components/prompt-input/attachments.test.ts src/components/prompt-input/build-request-parts.test.ts src/components/prompt-input/submit.test.ts
bun typecheck e2e/tsconfig.request-failure.json
set PLAYWRIGHT_PORT=48174&& bun x playwright test --config e2e/regression/playwright.request-failure.config.ts
```

类型检查覆盖依赖方，但不是所有包全量测试通过的声明。浏览器测试使用独立生产 preview 和合成 API/SSE，拦截非测试 origin 的 HTTP(S)，不连接运行中的桌面服务。

### 11.3 关键断言与覆盖边界

| 领域              | 已有修复回归                                                                                                                                                                                                   | 仍未覆盖或不能由此推出                                                                                                                                                           |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 首次初始化        | 多等待者、单 waiter 取消、可控时钟超时后迟到成功、失败/defect/中断、fresh scope 不复用；真实插件外层 materialization 暂停时，注册已完成但显式/默认解析仍等待，放行后成功                                       | 没有完整的多 Session admission＋两位置互不阻塞集成矩阵；fresh layer 不是实际 60 分钟 TTL 回收验收；成熟目录 reload 保留旧快照的诊断不能冒充所有 reload/runner 并发组合的修复回归 |
| Agent 首读        | 等待时无 Context Epoch、用户提升或模型请求；放行前发布非默认 Agent，首轮真实请求采用新提示、工具权限及步数上限，用户消息只出现一次                                                                             | 尚未在候选桌面包上验证冷启动 Agent 发布时序                                                                                                                                      |
| 失败终态          | 显式/默认模型 × 启动失败/超时、就绪后无默认模型；持久回放唯一终态、无伪造 assistant、后续 queue 保留；迟到就绪及 AgentSwitched 后 resume 不重放，新输入可执行                                                  | runner 矩阵中的启动错误为可控服务注入，真实插件物化另有集成测试；不是每种底层文件错误都已通过 admission→真实插件→UI 全链注入                                                     |
| 凭证与安全        | 真实目录 `hasKey=true` 时系统读取失败保留 `system-secret`，恢复成功；签名文件缺失保留 `receipt-key` 且此前不读目标 Key；正常轮换读取新值；既有锁、取消、恢复和删除回放组合通过；三种安全阶段日志不含合成秘密   | 未完成签名文件无效/权限拒绝及所有锁/文件故障的逐阶段断言矩阵；未证明历史故障由哪种凭证机制触发；未使用真实 Key 复测                                                              |
| PDF 协议与预算    | 两协议精确字段、原字节和文件 basename、历史顺序、禁止 image 字段；空文件/坏 Base64/MIME/source 本地拒绝且 HTTP 0；20 MiB / +1、重复附件及 Base64 填充、最终 overlay 后 UTF-8 32 MiB / +1；成功合成响应单次传输 | 20 MiB 边界使用 prepare 验证本地拒绝，未另计该用例 HTTP；并非完整 PDF 格式、加密、损坏或内容可读性验证；尚缺历史选择移除后重新计量等全部组合                                     |
| runner 主轮与标题 | Chat/Responses × 新/已命名 Session × invalid/valid/text 共 12 组合；坏 PDF 主轮 0，有效及文本主轮 1；新 Session 标题 1、已命名 0，标题无附件字节或文件名                                                       | 非真实供应商内容解析；不等于 UI 上传、草稿恢复、工具后继续及模型切换的完整端到端验证                                                                                             |
| UI 终态           | 英文 LTR、英文独立强制 RTL、阿拉伯语 RTL、简体中文 LTR；混合方向用户文本；重复实时事件仅一条 Error，busy 时无 Thinking/Retry，刷新持久恢复                                                                     | 仅 Chromium，不是 Firefox/WebKit/原生桌面验收；阿拉伯语新增错误文案使用英文 fallback，本轮未完成阿拉伯语翻译；未做截图级几何/交互审计                                            |

中文新增文案采用 typed i18n。术语复核参考 [VS Code 简体中文语料](https://github.com/microsoft/vscode-loc/blob/main/i18n/vscode-language-pack-zh-hans/translations/main.i18n.json) 的“初始化／凭据”和 [Firefox 简体中文错误页语料](https://github.com/mozilla-l10n/firefox-l10n/blob/main/zh-CN/toolkit/toolkit/neterror/netError.ftl) 的错误提示语气；这不是母语审校已完成的声明，尤其“提供商”一词仍需结合产品既有术语持续保持一致。除 en/zh 外新增 key 依照既有 fallback，不宣称所有 locale 已翻译。

### 11.4 创建回执签名依赖审查结论

**本轮不解耦，保持失败关闭；已改善分类，依赖仍保留。** 当前启动读取会校验已有回执所依赖的签名文件；初始化后的 `read` 也用于 `capture/resolve`，因此只读凭证解析仍可能在目标 Key 读取前失败。创建与精确重试需要签名密钥生成/核对请求指纹，恢复和删除重放还涉及 operation、实体身份及回执所有权，不能把这些路径简单改成“缺文件就忽略”。

本轮只补安全 stage，不改变校验入口或生成条件。已有精确重试、冲突拒绝、删除重放和准备事务恢复回归通过，但没有形成足以证明解耦安全的操作级新契约。后续若拆分 read/capture 校验，须单独证明启动、创建、精确重试、恢复和删除各路径仍保留实体绑定、指纹及防重放约束，再行实施；不得自动重建已有回执的密钥或迁移真实凭证。

### 11.5 生产性能对照与静态检查

基线在 session/timeline 修改前记录，后测使用同一生产构建 benchmark 参数，串行运行：端口 48173、CPU throttle 1、32 轮历史、20 个 delta、minimal 模式。日志分别为 `.tmp/repair-ui-baseline.txt` 与 `.tmp/repair-ui-after.txt`，每次 1 passed。

```cmd
rem packages/app
set PLAYWRIGHT_PORT=48173&& set TIMELINE_CPU_THROTTLE=1&& set TIMELINE_HISTORY_TURNS=32&& set TIMELINE_DELTA_COUNT=20&& set TIMELINE_MINIMAL=1&& bun x playwright test --config e2e/performance/playwright.config.ts session-timeline-benchmark
```

| 指标                      |            前 |            后 |
| ------------------------- | ------------: | ------------: |
| 初始内容观测时间 ms       |        580.62 |        312.67 |
| 完成观测时间 ms           |          5003 |          5184 |
| rAF gap P95 ms            |            18 |            19 |
| 最大 rAF gap ms           |            27 |            61 |
| gap >33 ms / >50 ms 次数  |         0 / 0 |         2 / 1 |
| long task 次数            |             0 |             0 |
| row / markdown 替换       | false / false | false / false |
| delivered / pending delta |        20 / 0 |        20 / 0 |

结构稳定性断言通过，但这是每侧单次、小规模 minimal 采样。后测出现 61 ms 帧间隔，不能据此声称无性能回退、统计显著改善或覆盖大历史、CPU 压力、视觉/几何性能；原始记录保留，不设置机器依赖的放行阈值。构建有动态/静态 import 共存、大 chunk 和 sourcemap 重名警告，未在本轮处理。

`git diff --check` 通过，日志 `.tmp/repair-diff-check.txt`。针对本轮涉及文件运行 Prettier 检查，除 `packages/llm/test/provider/openai-responses.test.ts` 中本轮 PDF 修改之外的一条图片生成工具数组格式外通过；为避免改动既有图片功能行，保留该格式问题并显式记录，不把格式检查称为全绿。清单与输出为 `.tmp/repair-format-targets.json`、`.tmp/repair-format.txt`。

### 11.6 收尾状态与后续验收

本轮状态为**实现及上述隔离验证完成，完整计划验收未完成**。保留以下独立待办，不通过修复总结隐式放行：

1. 按 11.3 补齐尚缺的多位置/多 Session、生命周期及故障注入矩阵；现有用例不是这些未测路径的替代证据。
2. 独立候选服务＋UI 合成传输，补齐 PDF 上传到主轮的完整浏览器链路、草稿/刷新、工具后继续和模型切换；仍不使用用户文档。
3. 获得后续授权后，做独立候选桌面包冷启动、慢机初始化、长空闲回收与 PDF 验收。30 秒默认值没有 Windows 首装 p99 依据，须以候选包数据评估。
4. 真实供应商 PDF 内容解析验收尚未执行，若安排必须另行授权并按主轮/标题分账记录调用数。用户确认上游正常的事实不因本地尚未做该验收而被改写。
5. Windows v1.0.8 首装调查继续暂停；本轮没有安装或修复该安装链路。图片编辑的独立工作区改动及发布阻塞也不属于本轮放行结论。

临时日志仅存当前工作区；本文已记录主要数值及限制，未把整个 `.tmp`、其他任务图片资源或用户数据纳入提交。没有执行 commit、push 或 publish。
