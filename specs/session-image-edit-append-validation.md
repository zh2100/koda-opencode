# 图片编辑结果追加：实施与本地验收记录

日期：2026-11-27；最近更新：2026-11-28。关联方案：[session-image-edit-append-plan.md](session-image-edit-append-plan.md)。

## 结论与执行边界

代码实现、主要本地分层回归及真实本地 Server＋production 浏览器联调已有通过证据；运行中模型隔离、持久边界强杀恢复、HTTP/SSE 分页及大 PNG 多卡实测已覆盖。Bun 1.3.14 App 全量现已通过测试层兼容处理；可确定复现的收据传输失败恢复缺陷已有修复和回归。前轮大图字节转换优化的四图重载受控对照中位数降低 60.26%。本轮完成隔离浏览器版本／渲染后端对照：147默认软件路径、同版D3D11、完整147新headless、158 Chrome D3D11与显式CPU路径均可复现缓存记录保留，不能将问题仅归于旧版／软件渲染，也不能建议升级或切换GPU作为修复。GPU detailed allocator语义与实际驻留／工作集不同。正式21 tests中18通过、3失败，失败与重新运行独立保留。**有限窗口不证明长期有界或应用无额外泄漏；内存、普通会话性能、新桌面候选包及完整失权UI／辅助技术仍未签核，完整验收不通过，暂不放行发布。** 最新补充见“应用级门槛收紧验证（2026-11-28）”；旧记录全部保留。本轮普通会话 36 个样本与 12 张不同图片连续编辑均完成，但没有关闭长期资源及完整性能门槛。

未提交、推送、发布或打桌面安装包；未调用付费供应商，未重启用户正在使用的应用或服务器。所有供应商响应均来自本地模拟服务，数据库均为测试隔离数据。浏览器分为 production preview＋route fixture 回归，以及 production 静态资源＋实际 V2 Server 路由联调两种，不能合称桌面安装包或真实供应商验收。

环境：Windows、Bun 1.4.3、Chromium；另以 `.tmp/bun-1.3.14/bun-windows-x64/bun.exe` 隔离验证仓库期望版本 1.3.14，未替换系统 Bun 或安装/升级桌面程序。

## 编辑器与草稿 Blob URL 生命周期修复（2026-11-28）

本轮针对已定位的两处表示／所有权问题修改生产代码，不把浏览器缓存调查当作产品已修复。仍仅使用所属隔离 production preview／合成 Server fixture、临时数据库与新浏览器 context；未启动桌面候选、重启现用 App／Server、改真实数据或调用付费供应商，未提交／发布。

### 修复与引用边界

- 编辑器结果从完整 Base64 data URL 改为 Blob URL；弹窗保留各版本可回看，关闭时撤销自身创建的结果 URL。调用者传入的普通预览 URL 不由编辑器撤销。
- 后续大图全 URL 检查暴露另一独立问题：草稿模块级 Map 持有已移除的 large.png URL，没有 revoke 路径。最初“原会话可见 original.png 持有”的假设被 DOM 诊断推翻：实际残留 URL 对应已移除附件，DOM images 为空。旧失败及修正诊断保留在 .tmp/image-lifecycle-20261128；诊断通过不冒充全 URL 释放通过。
- 移除模块级 URL Map。持久草稿／历史仅保存附件 ID，hydration 不为全部历史创建展示 URL；无持久 store 的临时引用持有 Blob 本体，不用全局 Map 保活。
- legacy／V2 当前附件和预览弹窗分别拥有自己的展示 URL，消费者移除／销毁时 revoke；异步读取结束前消费者销毁则不发布 URL。原始 Blob 仍由草稿 store 或临时恢复引用持有，不能因移除展示而破坏恢复。
- 普通发送及排队 followup 从 draftStore 按 ID 取原字节，再转请求数据，不依赖可见附件 URL 的寿命。没有删除持久 Blob、改变已有磁盘回收策略、引入跨会话缓存或隐藏 DOM。
- 新测试调用实际 URL 工厂、store、历史 prepend／normalize、发送字节转换实现。Happy DOM 的 fetch 不支持 blob scheme：首次 240 pass／2 skip／2 fail 保留；改为 node:buffer.resolveObjectURL 观察其实际原生 URL registry，没有替换产品实现或全局 mock。真实 Chromium 另测解码、fetch 和下载。

### 当前回归结果

- 指定 PATH 的 Bun **1.3.14**：App unit **884 pass／0 fail**；最终 browser tests **243 pass／2 skip／0 fail**。包括独立消费者互不失效、持久历史恢复、临时恢复原字节及晚到读取销毁边界。既有两个 TCP 测试仍 skip，不算通过。unit 日志仍有 directory mismatch 内部警告，未声称消除 Bun 警告。
- App bun typecheck 与 bun run typecheck:e2e:image-edit 最终均通过。
- production route-fixture 浏览器回归 **24/24**，零重试；包含原 22 项和新增 legacy／V2 草稿刷新恢复、原字节下载、移除后 URL 失效。编辑器关闭后其结果和独立预览 URL 失效，附件消费者 URL 仍可用；重开创建新 URL。这一轮不能回写成上一轮 22/22（上一轮为 21 项通过加修正后的单项通过）。

### 草稿修复的 production 对照

基线是**编辑器 Blob 修复已落地、草稿修复前的当前脏 App 快照**，不是 clean dev／全仓 feature-only。App src 全文件 SHA256 保留，其他 workspace 源码与依赖共享。先记录基线再改 session followup 调用；固定顺序 before/after/after/before/before/after，各 3 fresh contexts，串行、零重试、trace/video off，共 **6 tests／18 样本**。

| readiness | 修复前 | 修复后 |
| --- | ---: | ---: |
| 中位数 ms | 1470.413 | 1495.242 |
| 最小—最大 ms | 1258.986—1917.310 | 1204.238—1594.928 |

总体中位数 **+1.69%**；相邻三组配对 **-4.92%、+5.02%、+4.30%**，方向不一致，未设置机器相关通过阈值，**不能声称性能优化或全部普通会话性能通过**。全部慢／冷样本保留。此前编辑器修复的独立同序六轮对照为 1533.576→1491.718ms（-2.73%），配对 -9.60%、+10.26%、-1.53%；两组基线不同，不拼接成累计性能改善。

### 全 URL 清理与大图资源观测

真实本地 Server＋production UI 固定 before/after/after/before 四轮，独立浏览器／fixture，均完成 12 张不同 2048² PNG 编辑、下载、滚动、切会话；合成供应商收到首图与此前 11 张结果的精确字节，输入记录不变、无额外派发。两轮 before **预期并确认各残留 1 个无 DOM 的已移除附件 URL**；两轮 after 在相同清理点 **全部已创建 URL 均有 revoke、残留 0**。四轮各 1 test passed 指场景及对应 before/after 诊断断言完成，**不是修复前也满足全 URL 释放**。

| 轮次 | 编辑前工作集 MiB | 12 张工作集 MiB | 切回原会话 MiB | reload 后 MiB | 清理点残留 URL |
| --- | ---: | ---: | ---: | ---: | ---: |
| before 1 | 167.62 | 963.50 | 932.75 | 673.20 | 1 |
| after 2 | 167.82 | 948.80 | 928.49 | 671.09 | 0 |
| after 3 | 168.14 | 950.19 | 933.16 | 672.79 | 0 |
| before 4 | 169.09 | 938.84 | 929.04 | 667.16 | 1 |

Windows renderer WorkingSet64 是**工作集而非 RSS**，非图片专属；各检查点 OS renderer ID 无缺失。修复后切回 GC heap 约 15.00—15.11 MiB，reload 后约 12.04—12.14 MiB，但工作集仍高。**本次关闭的是已确认的模块级 URL 保留缺陷，不是约 1 GiB 工作集、GPU／原生资源或长期泄漏门槛。** URL revoke／DOM 清零／heap 回落均不证明原生立即释放；fixture 保留合成请求体，未测 Server 内存；强制 GC、URL marks、OS 采样有扰动；没有 GPU 驻留／memory-infra dump／长期 soak。原始逐轮、逐检查点数据均保留。

### 证据与未关闭门槛

- 当前证据：.tmp/image-draft-20261128 下 scope.json、after-source-hashes.json、changed-source.json、benchmark-{1..6}-*.txt、benchmark-results.json、benchmark-summary.json、memory-{1..4}-*-artifacts、memory-summary.json、regression-first.txt、unit-1314.txt、browser-first-1314.txt、browser-final-1314.txt、typecheck-final.txt、types-e2e-final.txt、hashes.json。
- 编辑器前一步证据：.tmp/image-lifecycle-20261128 下修正 red／green、六轮 benchmark 及原失败／修正 ownership 诊断。早期 driver 曾覆盖同名 stdout，已在前次记录说明；不声称所有原 stdout 从未被覆盖。
- 构建／fixture Bun 1.4.3，Playwright worker Node v24.19.0，Chromium 147.0.7727.15 默认 headless shell；未安装或升级浏览器。48187／48188／48189 仅用于所属隔离任务，不复用现有服务。
- **完整验收仍不通过，暂不放行发布**：普通会话全部性能场景、长期／百卡资源与 GPU 实际归因、完整失权 UI／辅助技术、新桌面候选包仍未签核。以上定向审查不代表审查脏工作区全部既有变更。

## 应用级门槛收紧验证（2026-11-28）

本轮不再扩大浏览器／后端矩阵，不修改生产行为。只启动所属的隔离 production preview／真实 V2 Server fixture，端口 48183／48184，独立浏览器 context、合成供应商与临时数据库；不触碰现用 App／Server、真实配置／凭据／数据库或桌面候选包。Bun **1.4.3** 用于构建、启动与本地 Server，Playwright worker 实测 **Node v24.19.0**，浏览器 **147.0.7727.15 默认 headless shell**；不同图片组实际 rasterization／compositing 均 disabled_software。

### 普通会话 production 对照

预先固定 12 次串行进程顺序 baseline/candidate/candidate/baseline/candidate/baseline/baseline/candidate/baseline/candidate/candidate/baseline，每次原有 session/composer readiness 场景 3 个 fresh contexts，零重试、无 trace/video，共 **12 tests passed／36 样本**。基线 App src 对照 HEAD 5ffc955a5810a1da8fd3d6b04b87844393356959 的 520 个文件验证，仅允许 CRLF/LF 差别；其他 workspace 源码、安装依赖、测试控制与 production 构建条件共用当前版本。不是整个仓库 clean dev 对照，也不能仅归因于图片功能。

| 项目             |                 基线 |             当前候选 |
| ---------------- | -------------------: | -------------------: |
| 样本数           |                   18 |                   18 |
| readiness 中位数 |          1516.449 ms |          1450.000 ms |
| 最小—最大        | 1103.761—2273.380 ms | 1071.316—2161.828 ms |

总体中位数 **-4.38%**；六个相邻双轮以各轮 3 样本中位数配对，差异依次 **+2.30%、-2.00%、-13.30%、+16.42%、-9.45%、-6.57%**。保留全部冷／慢样本，不挑快轮、不设置机器依赖通过阈值。本轮没有重现总体中位数回退，但方向不一致，**不据此关闭所有普通会话性能门槛**；旧 +4.48%、+10.12% 等结果未删除／改写。

### 十二张不同 PNG 的真实应用链路

独立临时手动测试从现有真实 Server 大图用例派生；同一会话累计 **12 张 2048×2048 PNG**，每张约 **4,861,710—4,862,103 bytes**。本地 canvas 使用固定 seed 123456789 + index × 7919，**12 个 SHA256 均不同**；首张与旧四图数据相同，其余内容不同。不是 12 张用户照片、百卡或长时间 soak。

**1 test passed（54.4 秒，采样窗口约 43.21 秒）**：依次上传／从上一张历史结果再编辑，12 次真实本地供应商派发，每次成功可解码；最终收到的 multipart 图片字节序列恰为首张输入及此前 11 张结果；末张下载逐字节匹配第 12 张。会话切换后卡片隐藏，同一文档的 12 个卡片 URL 均已 revoke，输入记录不变、无额外供应商请求。此次未执行旧四图 reload 性能分支及循环 soak 分支，不冒充已测。

以下为所属 browser CDP process IDs 对应 **renderer 的 Windows 工作集**，本组全部检查点 renderer PID 一致、OS 采样无缺失；不称 RSS，不等于图片专属占用，不与 GPU／allocator 相加：

| 检查点                   | renderer 工作集 MiB | GC 后 JS used heap MiB |
| ------------------------ | ------------------: | ---------------------: |
| 编辑前（已上传合成附件） |              172.05 |                  12.94 |
| 1 张                     |              305.64 |                  19.14 |
| 4 张                     |              606.91 |                  19.38 |
| 8 张                     |              990.57 |                  19.80 |
| 12 张                    |             1022.21 |                  20.29 |
| 切回原会话               |             1007.59 |                  15.08 |
| 原会话文档 reload 后     |              669.87 |                  12.03 |

loaded-12 包含尚未移除的初始附件；returned-original 前已移除附件、下载末图并滚动，因此不是只变化一个因素的对照。合成图生成、Playwright route、URL lifecycle marks、强制 GC 与 OS 采样会扰动负载，fixture／worker 仍持有合成请求体，本组不测 Server 内存；未录 memory-infra dump／GPU驻留。**工作集显著增加，切会话／reload 后未回到起点；JS heap 回落或 URL revoke 不能证明原生资源释放。不能判定泄漏、长期有界或全部由浏览器缓存造成。** 产品内存风险仍待策略与长期证据关闭。

### 证据与门槛状态

原始文件：`.tmp/image-gates-20261128/` 中 scope.json、results.json、summary.json、12 份 benchmark 日志、diverse-run.txt、diverse-artifacts、diverse-executed-source.ts、diverse-summary.json 与 hashes.json。保留初次 baseline 字节校验因 CRLF 失败、临时准备脚本边界定位／相对路径错误及缺少 type Page 的首次类型检查；只有换行规范化校验和类型导入被修正，没有放宽运行断言或自动重跑负载。局部类型检查修正后通过；执行版本源码独立保留，新增 type-only import 不改变运行行为。

当前状态：普通会话单场景与不同图片短窗口证据增加；长期／不同图片持续卸载的资源上界、GPU实际资源归因／产品策略、完整普通会话性能、完整失权 UI／辅助技术和经授权的新桌面候选包仍未签核。**完整验收仍不通过，暂不放行发布；本轮没有确认新的追加功能缺陷，也没有引入生产修复。** JSON 只追加 applicationGateFollowup，不改既有性能字段。

## 浏览器版本与渲染后端对照（2026-11-28，最新结论）

### 执行范围与实际后端

仅使用本机已安装的 Playwright 1.59.1 浏览器与 Chrome：Chromium **147.0.7727.15**、Chrome **158.0.8127.37**；Edge **158.0.4370.45** 仅启动隔离探测并关闭，未纳入循环矩阵。不下载、安装或升级浏览器，不连接现用浏览器／profile。Bun 1.4.3 启动命令及 48183 静态服务，worker 实测 Node v24.19.0。HTML、PNG SHA256、四图尺寸及 show／remove／release 交互保持前轮不变；每组目标三种模式各 120 轮，串行、零重试，无产品代码修改，无应用 production benchmark。

`DECODE_CACHE_BROWSER` 为显式手动配置选项，未知值直接失败；每个 JSONL scope 新增实际 `Browser.getVersion`、`Browser.getBrowserCommandLine`、`SystemInfo.getInfo`。本机默认 Playwright **headless shell**（不是 `chromium.executablePath()` 返回的完整 Chromium）报告 `ANGLE_SWIFTSHADER`、合成及 rasterization `disabled_software`；同一个 shell 加 D3D11 后报告 NVIDIA RTX 2070 SUPER、驱动 32.0.16.1088、合成／rasterization enabled。完整 147 Chromium 新 headless 同样可启用 D3D11。158 Chrome D3D11 的 Skia Graphite enabled，而 147 为 disabled，因此版本比较并非仅改变版本号。

Chrome `--disable-gpu --use-angle=swiftshader` 虽合成 disabled_software，**rasterization 仍 enabled**，不能称为纯 CPU 或与 147 默认完全匹配。补充显式 `--disable-gpu-rasterization` 后两项均 disabled_software，但 canvas／WebGL 等仍与 147 默认不同。参数和模式名不能代替实际状态。

### 第 120 轮观测（不是物理内存对账）

下表为 workload renderer 的 **`cc/image_memory` detailed allocator 报告值（MiB）／图片叶节点数**，顺序 unique／stable／elements。GPU 路径与 CPU 软件路径统计语义不同，不能据此直接比较真实显存／工作集。

| 浏览器／实际路径                                      | unique        | stable  | elements | 完成情况                  |
| ----------------------------------------------------- | ------------- | ------- | -------- | ------------------------- |
| 147 headless shell 默认软件路径                       | 464／1000     | 461／58 | 136／16  | 3/3                       |
| 同一 147 shell，D3D11                                 | **4933／493** | 312／27 | 67／7    | 3/3                       |
| 完整 147 Chromium，新 headless D3D11                  | **5311／571** | 316／31 | 67／7    | 3/3                       |
| 158 Chrome，D3D11，修正采样后独立运行                 | **5109／549** | 261／21 | 67／7    | 3/3；首次失败另保留       |
| 158 Chrome，SwiftShader、GPU rasterization 仍 enabled | 无完整结果    | 459／54 | 68／16   | **2/3，unique dump 失败** |
| 158 Chrome，显式禁用 GPU rasterization                | 478／1000     | 68／44  | 68／16   | 3/3                       |

默认 147 unique 第 60→120 轮 **826→1000**，592 条旧节点消失、766 条出现，234 条保留，支持软件缓存条目替换；158 显式 CPU unique 同样达到 1000 条。这不能推广为 GPU 缓存的上限。GPU 路径用 transfer-cache ID 命名，ID 可能复用，其 dump 节点变化不能单独证明物理 GPU 资源逐一回收。

D3D11 unique 在第 1／10／30／60／120 轮：147 shell **67／668／2002／4008／4933 MiB**，完整147 **67／671／2013／4029／5311 MiB**，158修正采样组 **68／672／2016／4035／5109 MiB**。对应最终 renderer 工作集／私有内存约 **505／231、500／224、475／228 MiB**，GPU 进程约 **378／606、294／480、274／481 MiB**。这些值不能相加证明物理占用；GPU 端还独立报告 transfer cache、Skia、shared images、Dawn 等可能重叠统计，没有测量专用显存驻留／驱逐。

已成功获取 **147** 的 `cc/tiles/gpu_image_decode_cache.cc`（googlesource 原始 base64、解码源码及响应状态保留）：detailed dump 遍历 persistent cache，`gpu/image_*` 以 `GetTotalSize()` 报大小，并明确有未关联 GPU 端资源 ID 的 TODO（约 1538–1550 行）；background 则报告 working*set_bytes*，与此次 detailed 语义不同。GPU 图片无 `locked_size` 字段，本轮分析记 **null／缺失**，绝不说“GPU 全部 locked_size=0”。此前软件路径的 0 仅适用于当时实际存在该字段的条目。未获取／核对158对应实现，不能以147源码解释全部158细节。GitHub fetch 工具失败及 HTTP429 原响应保留，不计为成功源码。

全部完整组在 release／清 HTTP 缓存／critical 通知后，该项未立即下降；reload 后该项为0，OS工作集不必同步回落。每组循环窗口约24–85秒，非时间匹配／长期负载；单次矩阵、版本／发行包／Graphite／canvas差异、截图／GC／memory-infra及同一browser跨context复用均限制因果推断。失败时 Playwright 重建 worker／browser，不能说全部模式使用同一browser。

### 失败、采样器修正与证据保留

正式六种配置、含第一次 Chrome D3D11 的独立失败运行，共 **21 tests：18 passed、3 failed**；累计 **2282** 次已完成 show／remove，191 次原生 dump 请求中190成功。完整的五个主要配置各3/3，不覆盖失败软件配置，也不将重新运行抹去第一次失败。额外D3D11 pilot、最终默认配置pilot各30轮均单独通过，不计入上述正式数。

- 首次 Chrome D3D11：unique 120轮完整（5172 MiB／552条）；stable 120轮后在pressure前OS查询非零退出，elements在第1轮后的OS查询失败。`Get-Process -Id ... -ErrorAction SilentlyContinue` 遇到CDP列出但查询前已退出的子进程可留下失败状态。保留日志、截图、原始trace／JSONL及当时源码，只修采样器：先收集可用进程，空集仍抛错，序列化后显式正常退出，并记录 `memoryMissingIDs`。分析仍要求活跃 workload renderer 的OS数据，未放宽操作／dump断言；新目录Chrome D3D11 3/3，前述失败仍有效。
- Chrome SwiftShader的unique在第1轮 `requestMemoryDump.success=false`，直接失败，未重试dump／状态动作，未挑选更快轮。stable／elements随后独立完成。显式CPU组是后端状态不同的补充实验，不是该失败组重跑通过。
- 原始完整浏览器有额外无Document的备用renderer。分析以各dump中活跃Document唯一匹配workload renderer，并核验同组PID不变、reload前timeOrigin不变／reload后改变，保留其他进程；不能取第一个renderer。按GlobalMemoryDump区间合并同PID分片，冲突即失败，附件hash逐一核对。
- 分析最初因缺失attrs、多个renderer假设而失败，日志保留；已修正为保留缺失值／唯一Document归因。一次launcher从错误工作目录启动在浏览器运行前失败，未改变应用或覆盖运行目录，说明保留。早期配置快照经历史SHA256验证，与新CPU配置／采样器版本分别记录，不冒充全组同版本。

原始证据、失败与脚本在 `.tmp/image-backend-20261128/`；性能JSON仅追加 `receiptBrowserBackendInvestigation`，保留前轮所有字段。此前最小复现的源码hash描述的是其历史版本，本轮新增采样／配置后的当前hash独立记录，不修改旧hash让其“匹配”。本轮没有App／Core／Server全量重验，历史通过不冒充本轮通过。

采样器退出机制另以本次自己的Node PID加不存在PID做只读最小验证：旧命令exit 1，新命令exit 0（`sampler-exit-reproduction.json`）。这证明部分PID缺失足以触发旧命令失败，不证明首次Chrome失败时具体哪个子进程何时退出；原失败未保存逐PID退出时序，原因归属仍有限。新采样器正式运行中记录的 `memoryMissingIDs` 均为空，不将其当作真实缺失PID分支已端到端覆盖。

收尾检查：图片专项e2e类型、定向Prettier、`git diff --check`通过；普通性能发现仍为66 tests／21 files，不含本手动复现。当前源码、正式日志／trace／采样／索引及全部历史性能字段哈希核验通过；48177／48179／48181／48183均ECONNREFUSED。证据为 `types-final.txt`、`final-format.txt`、`diff-check.txt`、`verification-final.txt`、`ports.txt`。这些定向检查不表示整个脏工作区已审查。未重启现用App／Server、启动桌面候选包、修改真实配置／凭证／数据库或commit／push／publish。

**结论：不是只在147默认软件路径出现；启用D3D11、完整Chromium和现有158 Chrome均可复现缓存记录保留，不能建议升级或切换GPU来修复产品。** 固定元素各路径在有限窗口更稳定，但不能直接引入隐藏DOM／跨会话缓存。下一步优先核对GPU端实际资源身份／驻留与驱逐，再设计会话／权限边界内有界资源复用及不同图片长期负载；任何产品策略都需独立安全／性能验证。**完整验收仍不通过，暂不放行发布**，普通会话性能、长期／不同图片、完整失权UI／辅助技术及经授权的新桌面候选包门槛不变。

## 独立 Chromium 最小复现与条目驱逐（2026-11-28，前轮记录）

### 可携带复现与执行范围

新增 `packages/app/e2e/performance/image-edit/decode-cache/`：零应用依赖的 `index.html`、仅监听 loopback 的静态 `server.ts`、显式手动 Playwright 配置与 `decode-cache.manual.ts`、操作 README。HTML 可单独复制并由本地 HTTP 服务提供，无框架、远程资源、计时器、持久存储、用户文件或应用脚本；自动化采集复用原生 trace helper。页面以按钮控制 prepare／show／remove／release，输出循环、PNG SHA256、URL create／revoke 与 DOM 图片数，不需要 App 构建、V2 Server、SDK、数据库、配置、凭证或供应商。

Windows、Chromium **147.0.7727.15**；Bun **1.4.3** 启动命令与隔离静态服务，但此次 `bun x playwright` 启动的 **Playwright worker 实测为 Node v24.19.0**（原始 `runtime.version/versions`）。不能从启动命令推断 worker 使用 Bun，也不将前轮记录追溯改写为本轮实测。只启动自己的 48183 静态服务，配置 `reuseExistingServer: false`、单 worker、零重试，未使用现用浏览器或桌面。自动化默认发现不包含 `*.manual.ts`，通用性能配置 `--list` 共 66 tests／21 files，无本复现。

三种模式按 **unique／stable／elements** 串行，各 **120 轮、每轮四图**，是同一个 Playwright browser 中三个隔离 context，不是三次独立浏览器启动。各组 PNG 均 **2048×2048、4,862,039 bytes**，SHA256 `2d0a3f8756591420c7b4706e24c65913c718e5befdd7b46ef38095d747d6989c`。unique 累计 480 次 create／revoke；stable、elements 各四个 URL 在最后 release 撤销。每轮解码和计数精确断言，compositor screenshot 确认绘制；不注入 URL wrapper、不拦截 HTTP、不录视频／Playwright trace、不调用应用。memory-infra、GC、截图和 Playwright 操作仍有干扰，**不是低干扰性能基准**。

### 原生条目与驱逐观测

| 模式                     | 第 1／10／30／60／120 轮 `cc/image_memory`（MiB） | 第 120 轮条目数 | 第 120 轮 renderer 工作集／私有内存（MiB） |
| ------------------------ | ------------------------------------------------- | --------------- | ------------------------------------------ |
| unique：新 URL／新元素   | 136／483／462／496／495                           | **1000**        | 811.25／233.67                             |
| stable：固定 URL／新元素 | 119／204／289／357／464                           | 64              | 727.63／152.48                             |
| elements：固定 URL／元素 | **136／136／136／136／136**                       | **16**          | 288.68／56.20                              |

循环结束窗口（包含准备后的检查点开销，不含最终 release 等尾段）分别约 **78.24／27.37／25.98 秒**；不是时间匹配比较或长期 soak。与前轮 helper 的 elements **68 MiB／8 条目**不同，本静态页面／交互／解码及布局路径的 elements 为 **136 MiB／16 条目**，不能选择较小值作通用上限，亦未证明差异的逐调用原因。

所有检查点所观察图片条目均报告 `locked_size=0`。unique 第 60→120 轮，在同一 cache 实例、按 dump 图片叶节点名比较：**856→1000 条，726 条旧记录消失，870 条新记录出现，130 条仍在**。第 120 轮有大小条目为 29×16 MiB＋31×1 MiB，其余 940 条没有 size 字段。这个窗口内确实发生了**条目替换／驱逐**，而非所有旧条目只增不减；1000 条与前轮核对的 Chromium 源码正常条目上限一致。但不证明长期有界、OS 总内存上限或所有消失条目的物理页已归还，叶节点名也不是 URL／PNG／消息 ID。stable 在同一窗口 42→64 条，新增 22 条；elements 保持同一批 16 条。

### 释放与缓存控制

三组依次执行：释放全部 URL／元素／源 Blob 引用、`Network.clearBrowserCache`、critical 压力通知、重新载入文档；各阶段均 GC 后读取进程计数并请求 detailed memory dump，无任意 sleep，不用压力成功返回代表全部消费者已完成回收。

- release／清 HTTP 缓存／压力后，`cc/image_memory` 分别仍为 **495／464／136 MiB**。HTTP 缓存清理不承诺清理解码缓存，不能将本结果当作该命令失效。
- reload 后三组该项均 **0 MiB／0 条目**，私有内存约 **36.66／35.70／35.16 MiB**；工作集仍约 **611.92／610.48／268.13 MiB**，再次说明 allocator 与 OS 工作集并非同步对账。
- 所有权边和 allocator 分片原样保留；分析按 GUID 对应 GlobalMemoryDump 时间区间，合并同 PID／ID／时间戳的无冲突分片、去重 ownership 边，不将父子／共享分配相加。

**结论：最小静态复现已具备，且首次直接观察到旧解码条目被替换，与缓存上限机制一致；不等于图片内存产品验收通过或应用无额外泄漏。** 当前不能以纯图片有限窗口替代不同内容、长期／多卡、权限安全及真实桌面验证，不据此增加隐藏 DOM、跨会话缓存或 reload workaround。下一步可在明确允许的独立浏览器版本／渲染后端对照中检验该复现，或先设计有界、失权即释放的资源复用；未向 Chromium 或第三方提交 issue。

### 回归、失败与证据

正式 **3 passed（约 2.7 分钟）**，360 次 show／remove 与 30 个原生 dump 全部完成；原始 JSONL／trace 与附件哈希一致，同组 renderer PID／循环内 timeOrigin 不变，reload 后文档改变。图片 e2e 类型及定向格式检查通过；本轮未改生产和旧 live helpers，故不无差别重跑旧 App／Core／Server／live 全量，前轮关闭诊断的 2/2 仍仅作为前轮证据。

首次类型检查捕获局部 `document` 遮蔽；修正后首次 pilot 又因 worker 中 `Bun` 未定义失败，改为 `process.version/versions` 后独立 30 轮 pilot 通过。失败日志、当时源码与错误截图保留，不覆盖／计入通过。分析脚本初次语法校验失败亦非通过证据。

全部原始数据、分析及 SHA256 在 `.tmp/image-minimal-20261128/`；性能 JSON 仅追加 `receiptStandaloneDecodeCacheInvestigation` 的摘要、精简阶段指标与完整证据索引，不覆盖全部历史性能、失败和前轮原始样本。**完整验收仍不通过，暂不放行发布**：内存长期／不同图片与产品策略、普通会话性能、完整失权 UI／辅助技术、新桌面候选包门槛不变。

测后源码／正式日志／trace／索引／采样哈希一致，前轮 ownership 记录保持不变；定向 Prettier 与 `git diff --check` 通过。48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。定向核验不代表整个脏工作区已审查；未重启现用 App／Server、启动桌面包、触及真实配置／凭证／数据库或 commit／push／publish。

## 图像所有权与纯图片对照（2026-11-28，前轮记录）

本轮只改默认关闭的测试诊断和记录，未修改生产图片／缓存生命周期。新增 `IMAGE_ACCEPTANCE_MEMORY_OWNER=unique|stable|elements` 与 `receipt-image-owner.ts`，复用原生 trace 流写入和压力采样。完成五组独立、串行 production＋隔离 Server 运行：轻量切换后 unique／stable、30 轮配速四图后 unique、轻量切换后 elements／unique。前三组 7 个阶段，后两组增加最终同源文档 reload 为 8 个阶段；前三组源码单独保存为 `owner-three-runs.ts`，不可将最终 helper 哈希冒充所有历史运行源码。

### 原始所有权与源码核对

前轮四图快照的 230 个 `at_raster/image_*` 条目均报告 `locked_size=0`；有大小的图片条目为 25×16 MiB、26×4 MiB，另有 4 KiB、32 KiB 的小图，其余 177 条没有 `size` 字段。图片条目的 ownership 边指向 renderer 的 `discardable/segment_*/allocated_objects/*`，说明这两项存在重叠归属，不能相加。无 `size` 的条目并非整个条目无内存成本。

已读取对应 **Chromium 147.0.7727.15** 的 [`software_image_decode_cache.cc`](https://raw.githubusercontent.com/chromium/chromium/147.0.7727.15/cc/tiles/software_image_decode_cache.cc)，原文保留。`OnMemoryDump` 按 `is_budgeted ? "budgeted" : "at_raster"` 命名；`image_*_id_*` 的 ID 来自 frame key hash，**不是 Blob URL、PNG 字节哈希或应用消息 ID**。`UnrefImage` 在 ref count 降至 0 时移除 budget、解锁，再按条目上限缩减；该文件正常上限为 1000。这解释了为何 `at_raster` 不能直接读作“仍在屏幕绘制”或“应用仍持有”，但快照的 `locked_size=0` 也不足以反推出所有 ref count 都为 0 或证明正常缓存。后续尝试下载头文件和 discardable 实现遇到 HTTP 429，响应保留，未将其当作源码证据。

### 同源纯图片对照

在同一测试页／renderer 中导航到 route fulfill 的无应用脚本 HTML，确认文档 timeOrigin 改变、标题及 main 就绪；不重启浏览器、不碰现用应用。空白控制预先持有一份相同 PNG Blob。每轮附加四个 300×300 `<img>`，逐一确认 `naturalWidth=2048`，请求 compositor screenshot 确保实际绘制，再移除 DOM。unique 每轮创建四个新 Blob／URL 并立即撤销；stable 复用四个 URL 但重建元素；elements 连元素也保留复用，直到清理阶段释放引用和 URL。每组均 30 轮，无任意等待或时间放行阈值。截图、trace、GC、CDP／Playwright 均有干扰，图像几何和应用不同，不能作低干扰性能比较。

| 控制运行                | 第 1／10／30 轮 `cc/image_memory`（MiB） | 第 30 轮图片条目／报告锁定条目 | 最终文档 reload 后（MiB） |
| ----------------------- | ---------------------------------------- | ------------------------------ | ------------------------- |
| unique，轻量前置        | 68／478／478                             | 282／0                         | 未执行                    |
| stable URL、重建元素    | 85／480／481                             | 368／0                         | 未执行                    |
| unique，四图前置        | 68／483／496                             | 336／0                         | 未执行                    |
| elements，保留四个元素  | **68／68／68**                           | **8／0**                       | **0**                     |
| unique，补充最终 reload | 85／478／480                             | 318／0                         | **0**                     |

这推翻了“仅复用 URL 就可消除增长”的简单假设：stable 仍接近 unique；保持同一批元素才在本次 30 轮控制中保持 8 个解码条目、68 MiB。**这不是直接采用隐藏 DOM／跨会话缓存的授权**：它主动保留图片元素，尚无失权、驱逐、不同内容、长时负载、辅助技术及产品性能方案，不能据此修改生产。

四图前置运行在应用内返回原会话后仍报告 **504.035 MiB**、236 条图片记录；更换为同源控制文档后，该项变为 **0**，同一 renderer 的 heap **16.71→1.49 MiB**、私有内存 **289.05→58.45 MiB**，但工作集仍约 **650.93 MiB**。独立 unique 的最终 reload 同样使该项 **480→0 MiB**、私有内存 **258.34→51.20 MiB**，工作集仍约 **629.34 MiB**。因此 allocator 消失不等于 OS 工作集同步释放，也不能把 reload 当同文档会话清理修复。

所有纯图片组移除 DOM、清理 URL 及压力通知后，该项未立即下降；unique 两次轻量前置运行第 10→30 轮为 **478→478／480 MiB**，但无大小条目数继续增长。不能把有限窗口平台当长期有界、按循环外推泄漏率或宣称无泄漏。每轮 unique 的 120 次 create／revoke 与 DOM 清零在本诊断自己的标量计数／状态断言中成立，不等于浏览器已回收解码缓存。

### 结论、证据与回归

**同类大块解码分配可在不运行应用脚本的纯 `<img>` 文档独立复现，且受图片元素重建影响；当前证据不支持只把 504 MiB 归咎于 Solid／收据资源未清理，也不排除额外应用保留。** ownership 已落到 discardable 分配，仍没有逐 URL／消息到 PaintImage 的可靠映射。下一步若继续，应以可携带的最小 Chromium 复现核对解码缓存保留／驱逐，或在隔离候选中检验明确有界、权限安全的资源复用；不要盲目加跨会话缓存、隐藏 DOM 或用 reload 遮掩。

五组正式诊断均通过；各组控制页不新增编辑 POST／收据 GET，fixture 最终供应商调用仍仅初始四次、会话输入不变、无意外请求。同一组 renderer PID 不变；导航阶段按预期更换 timeOrigin，纯图片循环内保持不变。trace 若有同 PID／时间戳／ID 的 allocator 分片，分析按 key 无冲突合并和边去重，不能挑一个分片或简单相加。全部 37 个正式 dump 成功，原始 trace 与附件哈希一致。

首次 pilot 因空 main 高度为 0，`toBeVisible` 正确失败；仅在测试 HTML 加入文本后再执行，失败日志、源码和 trace 保留为失败，不纳入通过数。分析脚本开发期间的语法／分片校验失败也未作为通过证据。证据目录 `.tmp/image-owner-20261128/` 包含逐轮计数、采样、原始 trace／GUID 索引、Chromium 源码、分析脚本和哈希；性能 JSON 仅追加 `receiptImageOwnershipInvestigation`，不覆盖旧性能或失败。

关闭控制／原生／所有权／性能开关后，实际隔离 Server 全用例 **2 passed（约 1.9 分钟）**；图片 e2e 类型通过。原生 helper 默认三阶段专项另 **1 passed**，确认 `native-before／native-repeat／native-pressure` 均成功，未被可选阶段改动破坏。本轮 Bun driver **1.4.3**，不是指定版本 1.3.14 全量重验。不无差别重跑无关旧专项。**内存验收仍未签核，完整验收仍不通过，暂不放行发布**；普通会话性能、长期／不同图片负载、完整失权 UI／辅助技术及经授权的新桌面候选包门槛不变。

测后定向格式与 diff 检查通过；本轮源码、五组正式 trace／索引／原始采样／逐轮计数／日志、历史 helper 和回归日志 SHA256 一致，前轮节拍调查数据保持不变。测试端口 48177／48179／48181／48183 均 ECONNREFUSED（本轮 `ports.txt`）。定向检查不代表全脏工作区审查。未重启现用 App／Server、启动桌面包、调用付费供应商、修改真实配置／凭证／数据库或 commit／push／publish。

## 节拍对照与原生分配诊断（2026-11-28，前轮记录）

### 测试改动与时间边界

仅修改测试 helper 与验收记录，不改生产代码。`IMAGE_ACCEPTANCE_MEMORY_CYCLE_MS` 默认 0，可选整数 0–10000；本轮设为 **2000**。每轮先完成会话／图片解码／编辑器／请求数断言，再按从初始采样结束起的绝对节拍等待，等待只用于工作负载配速，不替代 readiness 断言。新增逐轮 `workFinishedMs`、`returnedMs`、`deadlineMs` 原始记录，不以时间阈值放行。

仍以 production UI、独立测试 Server／数据库、合成供应商运行；Windows、Bun driver **1.4.3**、Chromium **147.0.7727.15**、48181、单 worker。串行 **navigation／cards／editor／editor／cards／navigation** 六组，各 **30 轮**，目标窗口 60 秒；不采 trace／快照、不包装新 context 的 URL API。初始与检查点仍有强制 GC、CDP／PowerShell、Playwright／HTTP 拦截等干扰。每组关闭建卡页面后才开始新 context 采样，逐组原始附件与 JSONL 哈希一致。

| 六组无 trace 对照 | 实际循环结束（秒） | 最大节拍迟到（秒） | 最终 heap（MiB） | 最终 renderer 工作集（MiB） | 最终 renderer 私有内存（MiB） |
| ----------------- | ------------------ | ------------------ | ---------------- | --------------------------- | ----------------------------- |
| 1 navigation      | 60.000             | 0.002              | 15.88            | 193.79                      | 114.36                        |
| 2 cards           | 60.000             | 0.135              | 16.81            | 898.20                      | 307.75                        |
| 3 editor          | 61.240             | 1.299              | 17.29            | 908.17                      | 310.66                        |
| 4 editor          | 61.121             | 1.933              | 17.29            | 903.32                      | 308.70                        |
| 5 cards           | 61.112             | 1.112              | 16.72            | 883.52                      | 293.32                        |
| 6 navigation      | 60.000             | 0.006              | 15.87            | 182.64                      | 103.10                        |

循环结束指最终返回断言及配速完成时刻，不含最终一次采样耗时、构建和建卡；中间检查点采样会消耗后续节拍预算。保留全部迟到，不为更严格时间匹配挑选／重跑某组。这是**近似时间匹配**，不是完全同时间、同操作成本或无自动化基线；仍只有分钟级相同四图。拉近时间后四图差异依然明显，但不能据此计算每轮泄漏率、独占归因或性能放行。

### 独立 memory-infra 诊断

另设默认关闭的 `IMAGE_ACCEPTANCE_MEMORY_DUMPS=1`，动态加载 `receipt-native-memory.ts`；与上述六组分开，navigation、cards 各一组 **30 轮／2000 ms**，实际约 **60.000／60.104 秒**。仅在循环结束后启动 Chromium memory-infra trace，顺序为：原生快照、无压力重复快照、发送 `Memory.simulatePressureNotification(critical)` 后快照。三阶段各先记录 GC 后进程／heap，再请求 detailed deterministic dump；原始 trace 以流写入，丢数据即失败且保留 `.partial`，本轮两份正式 trace 均完整。另有一组两次循环的 pilot 通过，单独保留，不并入六组。

CDP 返回 GUID 为 `0x1／0x2／0x3`，但 trace `ph=v` 事件本轮显示 `periodic_interval`、ID `0x0／0x1／0x2`。分析不假设它们等同：按 `GlobalMemoryDump` begin/end 区间和 GUID，再按时间戳及已核验 renderer PID 选取唯一 allocator 事件。原始进程元数据、共享所有权 graph 全部保留。

下表为**首次快照**中 renderer 报告的 allocator 大小，各项可能是共享或父子结构，**不得相加为总内存或与 Windows 工作集作等式对账**：

| Chromium allocator（MiB）                          | navigation | cards       |
| -------------------------------------------------- | ---------- | ----------- |
| `cc/image_memory`，其 `at_raster` 子项报告相同大小 | 0.035      | **504.035** |
| `discardable`                                      | 0.051      | 509.602     |
| `partition_alloc`                                  | 36.117     | 218.055     |
| `parkable_images.total_size`                       | 0.003      | 18.550      |
| `web_cache`                                        | 7.749      | 7.749       |

四图场景的 `cc/image_memory` 在无压力重复及压力后快照仍为 **504.035 MiB**，`discardable`、`partition_alloc`、`parkable_images` 上表值也未下降；压力前后 OS 工作集约 **885.7→883.5 MiB**、私有内存 **293.8→293.3 MiB**，不能解释为已回收大量图像内存。压力通知成功返回**不代表所有消费者完成回收**，这里没有任意 sleep 或宣称缓存清理成功。相同 `web_cache` 大小不等于所有浏览器图片缓存都相同。

这比仅看 JS heap 更具体：**一大块差异确实可定位到 Chromium 图像／光栅相关结构**。但仍无分配调用栈、逐资源拥有者与应用保留路径对应关系，不能证明这块均为合理缓存，也不能判定具体泄漏根因或排除泄漏。未据此盲改 Blob／URL／缓存生命周期；后续优先核对 `at_raster` 对应资源、共享所有权与不同图片负载，而不是继续只扩大循环数。

### 回归与证据

六组无 trace、两组独立原生诊断及一组两次循环的 pilot 均完成；每组正式图片场景恰 **120 次收据 GET**，navigation 为 0，控制 context 无编辑 POST、文档／renderer PID 不变、诊断 blob marks 为 0。fixture 最终核验仅初始四次供应商编辑、输入不变、无意外供应商请求。新 context 不新增逐轮 URL revoke 断言；原建卡切出与默认生命周期断言仍保留，不能合称新控制 context 已完成全部资源回收验收。

关闭所有控制／节拍／原生诊断／性能开关后，实际隔离 Server 完整联调 **2 passed（约 2.0 分钟）**，图片 e2e 类型通过。原始逐轮 schedule、采样、完整 trace、GUID 索引、分析脚本与 SHA256 在 `.tmp/image-time-20261128/`；性能 JSON 仅追加 `receiptMemoryPacedAndNativeInvestigation`，全部历史字段、慢轮与失败不覆盖。不无差别重跑不受影响的旧 App／Core／Server 专项。

测后源码、八组正式采样／日志、两份原生 trace／索引和回归日志哈希一致；定向 Prettier、`git diff --check` 通过（`final-format.txt`、`diff-check.txt`，不代表全脏工作区审查）。测试端口 48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。

**判定：节拍控制及原生分配定位取得进展，内存验收仍未通过，完整发布不放行。** 普通会话性能签核、长期／不同图片负载、完整失权 UI／辅助技术、经授权的隔离桌面候选包也仍待完成。未重启现用 App／Server、启动桌面包、调用真实付费供应商或 commit／push／publish。

## 低干扰分场景内存对照（2026-11-28，前轮记录）

### 方法与边界

只修改测试与记录，不改生产缓存、资源生命周期、协议或权限。live 大图用例新增默认关闭的 `IMAGE_ACCEPTANCE_MEMORY_CONTROL=navigation|cards|editor`，与 `IMAGE_ACCEPTANCE_SOAK_CYCLES=60` 配合，动态加载 `e2e/performance/image-edit/receipt-memory-control.ts`，不进入原 soak helper。场景分别为：轻量空会话往返、四张大图往返、四图并打开／关闭历史图编辑器后往返。

沿用 production 构建、隔离 Server／数据库与合成供应商；Bun driver **1.4.3**、Chromium **147.0.7727.15**、Windows、48181、单 worker。按 **navigation／cards／editor／editor／cards／navigation** 串行运行，每组 60 轮，共 360 轮；各组是独立测试运行。每组完成建卡后创建新浏览器 context，仅复制隔离测试 storage state；关闭建卡页面后才开始采样。控制 context 不注入 URL 包装、不记录 `acceptance:blob:` marks、不采 heap 快照或 Performance trace。仅初始、第 10／30／60 轮返回及第 10／60 轮目标加载／编辑器打开阶段强制 GC 并读取计数；保留 HTTP 拦截、Playwright 操作／断言、标量请求计数、CDP 和 PowerShell，故只是**相对低干扰，不是无自动化／无探针基线**。

六组实际采样窗口分别约 **21.5／68.3／82.6／85.0／69.9／22.4 秒**，不含 production 构建和初始建卡；不能按循环数冒充长期稳定性。各组同一文档、单一且不变的 renderer PID；仅查询测试浏览器 CDP 返回的进程 PID，未按进程名扫描或清理用户进程。Windows `WorkingSet64` 是工作集，不称 RSS；`PrivateMemorySize64` 不能独占归因为原生图片分配。四份收据仍使用相同 **2048×2048、4,862,039-byte PNG** 内容，不等于不同图片／百卡负载。

### 返回同一原始会话后的观测

下表各项为**初始 → 第 10 → 第 60 轮**，单位 MiB；不挑选较低采样或设置机器依赖放行阈值。

| 运行         | GC 后 JS heap         | renderer 工作集          | renderer 私有内存       |
| ------------ | --------------------- | ------------------------ | ----------------------- |
| 1 navigation | 12.16 → 15.93 → 16.09 | 146.02 → 174.96 → 236.90 | 66.16 → 95.02 → 159.00  |
| 2 cards      | 12.16 → 16.20 → 17.18 | 145.39 → 903.01 → 890.23 | 65.60 → 313.86 → 299.27 |
| 3 editor     | 12.16 → 16.78 → 17.84 | 144.53 → 924.56 → 893.70 | 65.65 → 322.14 → 307.30 |
| 4 editor     | 12.16 → 16.79 → 17.86 | 145.99 → 907.50 → 897.67 | 66.48 → 318.81 → 303.73 |
| 5 cards      | 12.16 → 16.21 → 17.18 | 148.82 → 906.89 → 904.93 | 68.84 → 316.69 → 314.13 |
| 6 navigation | 12.16 → 15.93 → 16.08 | 145.71 → 175.84 → 245.30 | 66.22 → 96.56 → 167.71  |

- **轻量切换也有增长，但不能解释全部图片差异。** navigation 最终 heap 约 16.08–16.09 MiB、工作集约 236.90–245.30 MiB；cards 最终约 17.18 MiB／890.23–904.93 MiB。场景差异涉及图片／JSON／Blob／解码／缓存及其自动化交互，尚不能精确分配归属，也不能将约 900 MiB 直接称为泄漏。
- **编辑器场景增加部分 heap，但未显示工作集每轮等量增长。** 两组 editor 最终 heap 约 17.84–17.86 MiB，工作集约 893.70–897.67 MiB；六组第 10→60 轮 heap 均有增长。没有关闭自动化的等价用户操作对照，也没有原生分配／retained-size 归因，不能声称代码缓存已解释全部增长或已排除泄漏。
- **DOM 稳定性取决于采样方式。** 稀疏检查点记录到 navigation 第 30 轮 43 documents／30308 nodes，以及另一组第 60 轮目标加载时 62 documents／43526 nodes，返回后回落至 6／4556；cards／editor 部分中间检查点也暂高。最终返回分别为 navigation **6／4556／481**、cards **6／4645／498**、editor **6／4746／498**（documents／nodes／listeners）。保留全部高点；不把前轮频繁强制 GC 下的稳定计数推广到稀疏采样，更不当作已释放所有原生资源。

### 断言、回归与证据

六组场景完成断言均通过。navigation 每组 **0 次收据 GET**；cards／editor 每组恰 **240 次收据 GET**，控制 context 均 **0 次编辑 POST**，同一文档未重载、marks 始终为 0。fixture 最终核验每组仍只有初始 **4 次供应商编辑**、`session_input` 不变、无意外供应商请求。新 context 内**不做逐轮 URL revoke 断言**，不冒充前轮完整生命周期 soak；原建卡页面切出时的四个 URL 回收断言以及关闭诊断的默认用例继续保留。

关闭所有控制／soak／性能诊断开关后，实际隔离 Server 完整联调再次 **2 passed（约 1.9 分钟）**；图片 e2e 类型检查通过。只修改测试层，不无差别重跑不受影响的 App／Core／Server 专项。原始 JSONL、Windows 进程内存 JSON、全部日志、分析脚本和 SHA256 在 `.tmp/image-low-20261128/`；性能 JSON 仅追加 `receiptMemoryLowInterferenceControls`，历史字段与失败保留。首次分析脚本误将附件副本算作第二份原始数据而退出；修正路径选择后额外核验六组原始文件与附件 SHA256 全部一致，未修改采样、未重跑测试，见 `analysis-selection-failure.txt`。

测后源码、六组采样／日志哈希及结构化汇总一致；定向 Prettier、`git diff --check` 通过（`final-format.txt`、`diff-check.txt`，后者仅既有 Windows 换行警告，不代表全脏工作区审查）。测试端口 48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。

**结论：低干扰分场景对照完成；原生内存项仍未通过，完整发布不放行。** 下一步需原生／浏览器缓存分配归因和时间匹配控制，而不是只按轮数对比；长期与不同图片负载、普通会话性能签核、完整失权 UI／辅助技术、经授权的隔离桌面候选包仍待完成。未重启现用 App／Server、启动桌面包、调用真实付费供应商或 commit／push／publish。

## 内存探针对照与预热快照（2026-11-28，前轮记录）

### 探针控制

仅修改测试 helper，不改生产行为。新增 `IMAGE_ACCEPTANCE_SOAK_PROBE=bounded`：每轮完成 URL 撤销断言和采样后，仅清理 `acceptance:blob:` 的诊断 marks；默认 `cumulative` 保留历史行为。bounded 模式从第二轮起 URL 创建／撤销计数为当轮值，不再是累计值，收据 GET 仍累计。并新增默认关闭的 `IMAGE_ACCEPTANCE_HEAP_SNAPSHOTS=1`，以 CDP 将原始快照逐块写文件，不在 Node 中拼接整份快照；结束拆除监听并关闭文件。第 0、10、最终轮可采快照，正常回归不采集。

相同 production 构建流程、隔离 Server／数据库和合成供应商，Bun driver **1.4.3**、Chromium **147.0.7727.15**、48181、单 worker，按 **cumulative／bounded／bounded／cumulative** 串行各 30 轮；这四轮不开 heap 快照或 Performance trace。各轮 URL 回收、每轮四次 GET、无额外供应商调用和会话输入等断言均通过；每轮依然只有初始四次供应商编辑。

| 四组 30 轮，无快照 | 初始 heap（MiB） | 最终 heap（MiB） | 最终 marks 数 |
| ------------------ | ---------------- | ---------------- | ------------- |
| cumulative 1       | 14.27            | 17.90            | 249           |
| bounded 2          | 14.30            | 17.93            | 8             |
| bounded 3          | 14.28            | 17.88            | 8             |
| cumulative 4       | 14.32            | 17.91            | 249           |

marks 确实积累，但 bounded 后仍有相近 heap 增长，**不能归因为诊断 marks 或声称清理探针已修复内存**。控制仅移除一种探针历史，不是完全无自动化／无诊断对照。原两组 30 轮数据保留，不与新轮次挑快合并。

### 独立 heap 诊断

两轮循环的预跑通过后，另做 bounded 30 轮及 bounded **60 轮**快照诊断，分别约 **173／352 秒**循环窗口，与四轮无快照趋势分开。后者同一文档的 heap 第 0／10／60 轮约 **14.28／17.33／18.36 MiB**；DOM 第 1 轮返回后保持 **6 documents／4794 nodes／464 listeners**。全部生命周期断言通过，60 轮恰 240 次 GET、240 个当轮新增 URL 均已撤销。仍是分钟级相同四图，不冒充小时级／大量不同图片验证。

完整 V8 快照已保存并可重新分析。按节点 type/name 比较**浅层大小**，第 10→60 轮：

- `code` **+1,065,948 bytes（约 1.017 MiB）**；包括编译指令流、TrustedByteArray、反馈／保护结构等。
- `object` **-8,416 bytes**、`array` **-6,404 bytes**、`closure` **-6,500 bytes**；不支持将这段后续增长简单描述成这些 JS 对象总量线性累积。
- Blob JS wrapper **2→2**、Uint8Array **1→1**、ArrayBuffer **6→6**、可见 `JSArrayBufferData` **1024→1024 bytes**；HTMLImageElement **12→14**。没有在这组快照中看到大图字节缓冲逐轮堆积的直接证据，**不证明原生 Blob／解码像素／GPU 内存全部释放**。
- 对新增较大 code／属性表节点抽取排除 weak edges 的最短根路径，包含应用 Worker／UI 响应式路径，也包含 **InjectedScript → asLocator → parseAttributeSelector** 的自动化路径。它们是抽样可达路径，不是 dominator／retained-size 分析；部分内部 ephemeron 表示仍存在，不能当作独占归属、具体泄漏根因或所有 code 均来自自动化的证明。

本轮将“增长大致发生在哪些 V8 类型，以及自动化参与观测”缩小到可复查证据，**原生内存项仍未验收通过**。未凭浅层快照重写缓存／生产生命周期。下一步需更低干扰控制、应用／自动化代码分离与原生分配归因；未完成的普通会话性能、完整失权 UI／辅助技术及隔离桌面候选包门槛仍保留。

### 回归与证据

关闭所有 soak／快照开关的实际 Server 完整套件 **2 passed**；图片 e2e 类型通过。日志 `.tmp/image-memory-20261128/live-default.txt`、`e2e-types-final.txt`。只改测试层，未无差别重跑旧 App／Core／Server 专项。

全部逐阶段原始数据、原始快照 SHA256、分析脚本、浅层统计和根路径保存在 `.tmp/image-memory-20261128/`，结构化记录追加至性能 JSON 的 `receiptMemoryInvestigation`。旧 `receiptLifecycleSoak`、历史失败和性能字段均保留。本轮未 commit／push／publish，未重启现用 App／Server，未启动桌面包或调用真实付费供应商。**完整验收仍不通过，暂不发布。**

测后核对测试源码与五份正式诊断快照哈希一致；定向 Prettier、`git diff --check` 通过（`final-format.txt`、`diff-check.txt`，后者仅既有 Windows 换行警告，不代表全脏工作区审查）。测试结束 48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。

## 四图重复生命周期与内存观测（2026-11-28，前轮记录）

### 范围与改动

只增加测试诊断，不改生产行为。live 大图用例通过 `IMAGE_ACCEPTANCE_SOAK_CYCLES` 显式开启（整数 0–100，默认 0），动态导入 `e2e/performance/image-edit/receipt-soak.ts`；默认发现／普通回归不执行循环。两组独立 production 构建与隔离 V2 Server／数据库、合成供应商，Bun driver **1.4.3**、Chromium **147.0.7727.15**、48181、单 worker，串行各 **30 轮**，无 Chrome Performance trace。

每轮在同一浏览器文档中进入四卡会话，等待四张 2048×2048 PNG 解码；打开历史图编辑器、关闭，再回到同一个原始／对照会话。四个阶段各强制 GC 后记录 CDP heap／DOM 计数与测试浏览器 CDP 给出的 PID；仅这些 PID 经 Windows `Get-Process` 读取 `WorkingSet64`／`PrivateMemorySize64`。工作集不是 RSS，私有内存包含但不单独归因于图片原生分配；不加总为“图片内存”。

每组采集 121 个阶段样本（初始一次＋30×4），循环采样窗口约 **168／172 秒**，不是小时级稳定性测试。初始采样已在创建、下载、切出四卡之后，不是冷浏览器基线。四份收据使用相同 PNG 内容；探针本身有 URL performance marks、请求计数、CDP 与 PowerShell 开销，未做无探针对照。这是资源诊断，不与无 trace 就绪／解码计时混算，不设置机器依赖放行阈值。

### 结果与风险

| 返回同一对照会话后的观测（MiB，除 DOM 外） | 第一组：初始 → 第 30 轮 | 第二组：初始 → 第 30 轮 |
| ------------------------------------------ | ----------------------- | ----------------------- |
| 强制 GC 后 JS heap                         | 14.39 → 17.94           | 14.24 → 17.91           |
| 渲染进程 Windows 工作集                    | 580.56 → 923.29         | 571.93 → 903.09         |
| 渲染进程私有内存                           | 230.53 → 333.15         | 228.29 → 328.36         |
| documents／nodes／listeners                | 4/3154/386 → 6/4794/464 | 4/3154/386 → 6/4794/464 |

两组从第 1 轮返回后，DOM 三项计数均保持 **6／4794／464**。第 11–30 轮返回工作集范围分别 **908.92–936.41 MiB／902.24–934.53 MiB**，并非每轮等量增长；但同期 heap 仍由约 **17.34 MiB** 增至约 **17.9 MiB**。**不能据此判定泄漏，也不能宣布稳定无泄漏**；缓存、探针自身累积、应用保留与原生分配尚未分离。未据此盲改缓存或 URL 生命周期。

生命周期断言两组均通过：每组新增 **120 个结果 URL，120 个全部撤销**；恰 **120 次收据 GET**（编辑器复用卡片 Blob，每轮四次），无额外供应商调用或会话输入，初始建卡每组仍仅四次供应商调用。下载字节一致、滚动与原大图断言仍保留。该通过不代表原生内存已经回收至基线。

预跑曾错误期待每轮五次 GET，在首轮断言失败；检查生产实现确认编辑器复用卡片 Blob 后，修正为四次。失败 `.tmp/image-soak-pilot.txt`、`.tmp/image-soak-pilot/` 原样保留；修正后两轮预跑通过（`.tmp/image-soak-pilot-fixed.txt`），不是通过改生产或放宽资源回收条件消除失败。

关闭 soak 的实际 Server 完整回归 **2 passed**（`.tmp/image-soak-20261128/live-default.txt`）；图片 e2e 类型检查通过（`e2e-typecheck.txt`）。本轮只改测试层，未无差别重跑 App 单元或旧 Core／Server 专项。原始逐阶段 JSONL、Windows 内存 JSON、全部循环样本及哈希见 `.tmp/image-soak-20261128/summary.json`，追加到性能 JSON 的 `receiptLifecycleSoak`，旧字段和失败不覆盖。

两个测试源码的测后哈希核对一致，定向 Prettier 与 `git diff --check` 通过（`final-format.txt`、`diff-check.txt`，后者仅 Windows 换行警告）；不代表审查整个既有脏工作区。结束时 48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。

**判定：四卡 60 轮生命周期有限通过；内存验收仍未通过，完整发布仍不放行。** 下一步需区分探针开销与应用 retained heap，并以控制场景／保留路径定位；还缺更长时段及更多不同图片、原生分配归因、普通会话性能签核、完整失权 UI／辅助技术矩阵和经授权的隔离桌面包验收。未重启现用 App／Server、启动桌面包、调用真实付费供应商或 commit／push／publish。

## 大图转换热点优化与消融对照（2026-11-28，前轮记录）

### 定位与改动边界

本轮先对上轮最终候选快照做仅延迟加载 `ImageEditResult` 的临时消融，其他源码与依赖保持一致。production 六轮交错、每个变体九次就绪采样：完整候选中位数 **1528.024 ms**，lazy 变体 **1479.177 ms（-3.20%）**。相邻轮方向不一致，且基准无图片卡片，不据此归因或把 lazy 改动并入生产。临时快照、源码哈希、范围和全部数据保留在 `.tmp/image-ablation-20261128/`。

随后以实际隔离 V2 Server、合成供应商运行三轮四张 2048×2048 PNG 场景，每图 **4,862,039 字节**。新增 opt-in `IMAGE_ACCEPTANCE_PERFORMANCE=1`，创建四卡后重载并等待全部解码，采集标准 Resource Timing：三轮 **5169.806 / 4019.882 / 5664.053 ms**，每轮恰四次收据 GET，响应体合计 **25,931,656 字节**。这是 JSON/Base64 响应体大小，不是 PNG 总大小；不能把整个重载时间称为纯网络或纯解码时间。

全流程诊断首次因 Chrome `dataLossOccurred` **失败**；原 `.json.partial` 和失败日志保留，不纳入有效诊断。随后只缩短 trace 至四图重载窗口，未放宽完整性检查，取得完整优化前后 trace。前 trace 采样约 **2659.941 ms** 映射到卡片收据加载／字节转换（async 恢复帧部分映射至函数入口），而 `Layout` 约 **41.883 ms**；支持针对转换做最小改动验证，不单凭采样就声称精确逐语句耗时。

生产改动仅将卡片中的 `Uint8Array.from(atob(data), callback)` 替换为 `imageBytes`：一次 `atob`，预分配 `Uint8Array` 后按索引填充，避免大型字符串迭代器及逐字节回调成本。独立命名 helper 为此转换边界提供真实实现测试：空值、全部 256 字节值、5 MiB＋尾部和坏 Base64。仍使用相同已认证收据、Blob、AbortController 与 URL 清理；不改公共协议、权限、派发或恢复策略。

测试辅助改动：live 大图用例增加 opt-in 重载／短窗口 Chrome trace，默认回归保留原操作顺序；fixture 允许 `IMAGE_ACCEPTANCE_ASSETS` 指定隔离 production 产物以交错比较，默认仍读 App dist；trace 文件写入按 Buffer／string 分支修正类型重载，未改变丢数据即失败的规则。

### 优化前后受控四图对照

保留优化前 dist，独立构建优化后 dist；同一 Server fixture、依赖、Chromium、Bun 1.4.3 driver、48181 端口、单 worker、每轮独立测试数据库，按 **前／后／后／前／前／后** 串行执行，不开 trace。产物逐文件哈希见 `asset-manifests.json`。全部六轮通过，未删除慢轮。

| 四图重载至全部解码 | 优化前                         | 优化后                         |
| ------------------ | ------------------------------ | ------------------------------ |
| 三轮采样（ms）     | 7115.308 / 4562.102 / 6293.073 | 2500.607 / 2937.498 / 1748.175 |
| 中位数（ms）       | 6293.073                       | 2500.607                       |
| 中位数差异         | —                              | **-3792.467 ms（-60.26%）**    |
| 滚动首尾往返（ms） | 195.120 / 167.729 / 349.773    | 205.499 / 160.152 / 158.082    |

每轮均核对四卡解码、四次 GET、下载原字节一致、供应商恰四次编辑、无额外输入，以及同文档切会话后四个结果 URL 全部释放。trace 独立于这些无 trace 采样：优化后新转换 helper 约 **149.794 ms** 采样自耗时，`atob` 约 **79.183 ms**；原卡片热点不再主导。微任务 span 从约 **3734.869 ms** 降至 **1115.553 ms**，嵌套 span 不相加，诊断值不当作基准统计。

限制：四卡使用相同 PNG 内容的四份不同收据；计时包含导航、自动化和断言轮询；新增重载使 heap 的初始／四卡值跨文档，不能作为 retained-heap 比较。URL 释放仍在重载后的同一文档内验证。未覆盖百卡 soak、RSS、GPU 或全部原生 Blob 内存，未设置机器依赖放行阈值。

### 最终源码就绪对照与回归

最终优化候选与 HEAD/dev App 源码另做六轮交错、各九次 session/composer 采样；依赖和其他 workspace 包、desktop version define 等控制方式沿用上轮。基线中位数 **1815.417 ms**，候选 **1809.311 ms（-6.106 ms，-0.34%）**。不是全仓干净前后对照；旧 **+10.12%**、**+4.48%** 和早期历史波动原样保留，不能挑选此次接近持平的结果宣称已排除回退，也不能把无图基准变化归因于转换优化。

| 受影响回归                                              | 结果                                                       | `.tmp/image-ablation-20261128/` 下日志                                 |
| ------------------------------------------------------- | ---------------------------------------------------------- | ---------------------------------------------------------------------- |
| App test:unit，固定 PATH                                | Bun 1.3.14：**884 pass / 0 fail，3491 expects，114 files** | `app-unit-1314.txt`                                                    |
| App test:browser，固定 PATH                             | Bun 1.3.14：**240 pass / 2 skip / 0 fail**                 | `app-browser-1314.txt`                                                 |
| 完整 production 编辑器／恢复／键盘                      | **21 passed**                                              | `browser-final.txt`                                                    |
| production＋实际本地 V2 Server 完整套件，默认无重载探针 | **2 passed**                                               | `live-final.txt`                                                       |
| App／Server 类型及图片 e2e 类型                         | 通过                                                       | `app-typecheck.txt`、`server-typecheck.txt`、`e2e-typecheck-final.txt` |

两个 skip 和 Bun `directory mismatch` 诊断仍存在，未伪称修复运行时。早期引入 trace helper 时出现 TypeScript 重载失败，分支写入修正后最终类型检查通过；首次失败日志保留。Core／Server 生产行为未改，不无差别重跑旧生产专项。新的完整回归与专项、性能轮次覆盖重叠，不累计成功数。

全部原始结构化采样、有效 trace 摘要、失败诊断路径追加至 `session-image-edit-append-overall-performance.json` 的 `imageConversionInvestigation`，未覆盖历史字段。完整浏览器 trace 文件、日志和产物保留在 `.tmp/image-ablation-20261128/`。最终优化快照的卡片与转换 helper 哈希与工作区一致；定向 Prettier 和 `git diff --check` 通过（`final-format.txt`、`diff-check.txt`，后者仅现有 Windows 换行警告，不代表审查整个脏工作区）。测试结束 48177／48179／48181／48183 均 ECONNREFUSED（`ports.txt`）。

**判定：大图转换热点有因果指向的最小优化及受控收益，普通会话性能仍保留波动风险；完整验收仍不通过，暂不发布。** 后续仍需普通会话性能签核、长期负载／原生内存、完整产品失权状态与辅助技术矩阵，以及经授权的隔离桌面候选包冷启动／升级／重启后再编辑。没有重启现用 App／Server、安装或启动桌面包、真实付费供应商调用或 commit／push／publish。

## 离线恢复修复与性能定位（2026-11-28，上一轮记录）

### 确定性复现与修复边界

- 新增 production 用例：历史消息先返回，随后只使 receipt GET 传输失败，恢复网络后期待 PNG 自行解码。未修复首跑在 `naturalWidth === 128` 处失败，卡片停在失败提示；日志及原始失败输出：`.tmp/image-next-offline-before.txt`、`.tmp/image-next-offline-before/`。
- `packages/app/src/components/image-edit-result.tsx` 在浏览器 online 或 Server SDK 事件流 recovery 时，仅对 `ClientError.reason === "Transport"` 的失败重读同一收据。epoch／attempt 记录处理“联网早于在途请求失败返回”的竞态；正常、在途和 HTTP 错误不因此自动重读。组件卸载移除监听，原 AbortController 和对象 URL 清理保持不变。
- 仅重试已认证的 GET receipt，沿用消息自身 sessionID／editID 和原 location；不提交编辑、不发供应商请求、不创建或公开旧结果。HTTP 403 保留错误与手动 reload，不自动反复重试。
- 四组新增专项：失败后联网、联网早于失败返回、仅事件流恢复、HTTP 403 后手动重读。断言同一收据只读两次，编辑 POST 始终一次。`.tmp/image-next-recovery-guards.txt`：4 passed；完整回归也包含这四组。403 用例核对 online 后未新增自动读取，随后才点手动 reload。
- 旧 live 失败与该缺陷吻合；**原失败完整时序未被重建**。修复及以下两轮通过增强了恢复证据，不删除旧失败，也不把有限复跑当作所有网络故障均已排除。

### 修复后的受影响回归

各项覆盖重叠，不累计；仍只用隔离服务、合成供应商和临时数据。

| 范围                                     | 结果                                                           | 日志                                                                       |
| ---------------------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------- |
| App `test:unit`，固定 PATH               | Bun 1.3.14：881 pass / 0 fail；3487 expects，113 files         | `.tmp/image-next-app-unit-1314.txt`                                        |
| App `test:browser`，固定 PATH            | Bun 1.3.14：240 pass / 2 skip / 0 fail；1058 expects，28 files | `.tmp/image-next-app-browser-1314.txt`                                     |
| production 编辑器完整回归                | Chromium：21 passed，含四组恢复及原四组键盘／方向用例          | `.tmp/image-next-browser-final.txt`                                        |
| production＋实际本地测试 V2 Server，首轮 | 2 passed，保留 trace；含离线恢复及大 PNG 多卡                  | `.tmp/image-next-live-fixed.txt`、`.tmp/image-next-live-fixed/`            |
| 同一 live 套件独立整套复跑               | 2 passed，保留 trace，未变更代码或放宽断言                     | `.tmp/image-next-live-repeat.txt`、`.tmp/image-next-live-repeat/`          |
| App 类型与图片 e2e 类型                  | `bun typecheck`、`bun run typecheck:e2e:image-edit` 通过       | `.tmp/image-next-app-type-final.txt`、`.tmp/image-next-e2e-type-final.txt` |

指定 Bun 仍需固定子进程 PATH，`directory mismatch` 诊断仍出现；2 skip 为既有 TCP／lost ACK 项，并未补测。Core／Server 生产行为未修改，未无差别重跑其旧专项。

定向 Prettier 检查与 `git diff --check` 通过（`.tmp/image-next-final-format.txt`、`.tmp/image-next-diff-check.txt`）；结束时测试端口 48177／48179／48181／48183 均为 ECONNREFUSED（`.tmp/image-next-port-check.txt`）。快照准备时的超时与两次脚本错误日志保留，随后仅调整临时复制脚本并成功完成；不是测试通过证据，也未修改旧快照。

### 最终功能代码快照性能与诊断

新的 `.tmp/image-next-performance/` 保留独立快照、构建日志、全部原始 payload、runID 和六轮日志；候选包含焦点及本次恢复修复。`candidate-files.json` 中编辑器、结果卡片和浏览器测试的 SHA256 已与测后工作区核对一致。基线仍是 HEAD `5ffc955a5810a1da8fd3d6b04b87844393356959`，`dev` 仅目录名；依赖／其他 workspace package 共享当前源码，不是全仓库干净 baseline。

固定 production、Bun 1.4.3、Chromium、port 48183、单 worker、无 trace；串行顺序 baseline／candidate／candidate／baseline／baseline／candidate，每轮三次：

| 指标                 | HEAD App 基线                  | 最终功能代码 App 候选          |
| -------------------- | ------------------------------ | ------------------------------ |
| 三轮各自中位数（ms） | 1507.093 / 1424.776 / 1413.628 | 1488.634 / 1469.068 / 1579.569 |
| 全部九次中位数（ms） | 1424.776                       | 1488.634                       |
| 候选相对基线         | —                              | +63.858 ms（+4.48%）           |

六轮场景断言全通过；**不是性能放行**。旧 +10.12% 和历史 +76.71%／+14.05% 均原样保留，不选快轮、不混合基线。数据新增至性能 JSON 的 `finalCandidateAppComparison`，未覆盖 `controlledAppComparison` 或 `readinessRuns`。

另在修改前后分别记录一次当前工作区的三次采样：1883.958／1732.295／1593.071 ms 与 1703.824／1519.239／1422.901 ms；日志 `.tmp/image-next-performance-{before,after}.txt`。非交错且受时间／系统波动影响，仅是修改前后的局部诊断，不宣称恢复修复带来性能提升。

独立开启标准 Chrome trace，各 variant 三份：`.tmp/image-next-performance/traces/{dev,candidate}/`；完整原始 trace、SHA256、source-map 采样摘要及分析脚本引用已写入性能 JSON 的 `chromeTraceDiagnostics`。trace 不与无 trace 的 18 次样本混算。

- 两组主要采样仍集中于 Solid 响应式／DOM／store、virtual-core 和 DOMPurify；App 采样可见 command、message-timeline 等共同路径，未建立候选特有的慢点或图片追加因果链。
- 未观察到 image-edit 源码采样帧，但该通用 readiness 场景没有结果卡片；这不是“没有图片开销”的证明，也不覆盖图片密集路径。
- trace 覆盖的生命周期比 ready 窗口长，采样 self time 近似且命名 duration 可能嵌套；不能加总成 readiness 耗时。无阈值／显著性／因果结论，未据此改生产性能路径。
- 性能定位取得了范围限制和可复查 trace，**根因仍未定位，性能项保持未签核**。后续需更窄的 App diff 消融对照及图片密集场景，而非直接归咎于恢复监听或无依据改造编辑器加载。

### 当前发布结论

**完整验收仍不通过，暂不放行发布。** 已修复并验证确定性收据恢复缺陷；旧间歇失败的全部时序仍未知。性能差异的原因和可接受性、新桌面候选包的隔离冷启动／升级／重启再编辑、完整辅助技术／失权状态／长期原生内存验收仍未完成。没有启动／安装新桌面包、重启现用 App／Server、调用真实或付费供应商、修改真实配置／凭证／数据库，未 commit／push／publish；没有逐项验收整个脏工作区。

## 继续验收（2026-11-28，前轮历史结论）

**完整验收仍不通过，暂不放行。** 本轮解决了指定 Bun 的本地测试执行和键盘焦点返回问题，但不能用这些通过项抵消性能、离线恢复可靠性、桌面候选包和辅助技术缺口。没有逐项验收整个脏工作区的其他改动。

### 本轮修改

- `packages/app/happydom.ts`：仅 Windows＋Bun 1.3.14 注册测试 onLoad plugin，向 TSX 前置 `@jsxImportSource solid-js/h` 和 `@jsxRuntime automatic` 指令。最小复现证实文件指令可绕过本机 override／JSX runtime 解析失败；未安装 React、修改生产 JSX、删测试或放宽断言。**Bun 的 `directory mismatch` 诊断仍出现**，不声称已修复 Bun 本身；干净 CI 环境尚未复核。
- `packages/ui/src/components/dialog.tsx`：增加可选的 `onCloseAutoFocus` 透传，未提供时保持原行为。`packages/app/src/components/dialog-image-edit.tsx` 记录发起元素，仅在原页面上下文仍有效且元素仍连接时，关闭后返回焦点（不滚动页面）。未改变图片派发／持久化语义。
- `masked-image-edit.spec.ts`：四组 en LTR／en 强制 RTL／ar RTL／zh LTR 补充卡片 Tab／Shift+Tab 顺序、模态 accessible name、连续 30 次 Tab 和 3 次 Shift+Tab 不逸出、Escape 后回到原按钮及重新打开。首跑四组都在返回焦点断言失败，修复后通过；没有在测试中手动补焦点掩盖失败。
- 四组补充 `html.style.zoom = "2"` 的图片解码、卡片内水平边界检查和截图，随后恢复。已查看 en RTL、ar RTL 的放大截图；这是 **200% CSS zoom 的局部布局检查**，不是浏览器原生缩放、400% reflow 或完整无障碍认证。阿语新文案仍为英文 fallback。

### 最终受影响范围回归

各项覆盖有重叠，不相加。日志路径均相对仓库根目录。

| 范围                                     | 结果                                                                                  | 日志                                                                                  |
| ---------------------------------------- | ------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| App 正式 `test:unit`，固定子进程 PATH    | Bun 1.3.14：881 pass / 0 fail，3487 expects，113 files                                | `.tmp/image-release-app-unit-final-1314.txt`                                          |
| App 正式 `test:browser`，固定子进程 PATH | Bun 1.3.14：240 pass / 2 skip / 0 fail，1058 expects，28 files                        | `.tmp/image-release-app-browser-final-1314.txt`                                       |
| UI 包现有单测                            | Bun 1.3.14：27 pass / 0 fail，38 expects，4 files；不等于全部 Dialog 行为专项         | `.tmp/image-release-ui-unit-1314.txt`                                                 |
| production 编辑器／追加完整浏览器回归    | Chromium：17 passed；含上述四组焦点／缩放检查和普通预览／设置 Escape 回归             | `.tmp/image-release-browser-final.txt`                                                |
| production＋真实本地 V2 Server，最终首跑 | 1 passed / 1 failed：离线后卡片出现，但 receipt 读取失败、图片未解码；大 PNG 用例通过 | `.tmp/image-release-browser-live-final.txt`                                           |
| 同一 live 套件独立复跑，开启 trace       | 2 passed；未改生产代码或断言，不据此认定首跑已修复                                    | `.tmp/image-release-browser-live-repeat.txt`                                          |
| App／UI 类型及图片 e2e 类型检查          | 各 package `bun typecheck`、App `bun run typecheck:e2e:image-edit` 均通过             | `.tmp/image-release-{app,ui}-type-final.txt`、`.tmp/image-release-e2e-type-final.txt` |

复现指定 Bun（Windows cmd，`packages/app`）：

```text
set PATH=D:\opencode\.tmp\bun-1.3.14\bun-windows-x64;%PATH%&& bun run test:unit && bun run test:browser
```

必须检查日志中的 `bun test v1.3.14`。此前 `.tmp/image-release-app-{unit,browser}-1314.txt` 虽由指定二进制执行 `run`，内部裸 `bun` 实际为 1.4.3，**不作为 1.3.14 证据**；固定 PATH 的 `*-path-1314.txt` 及上表最终日志才是指定版本通过证据。2 个 skip 是已有 TCP／lost ACK 测试，未补测或改为通过。

### 受控 production 性能：有对照，但仍不放行

比较 `.tmp/image-release-20261128/dev`（名称为 dev，实际是 HEAD `5ffc955a5810a1da8fd3d6b04b87844393356959` 的快照）与当时当前 App 源码快照。共享工作区依赖 junction／其他 package 当前源码，固定 desktop version define、当前性能 harness、Bun 1.4.3、Chromium、端口 48183、单 worker、production 构建及无 trace；各轮串行，顺序为基线／候选／候选／基线／基线／候选，每轮三次。

| 指标                     | HEAD App 基线                  | App 候选快照                   |
| ------------------------ | ------------------------------ | ------------------------------ |
| 三轮各自中位数（ms）     | 1329.503 / 1377.580 / 1309.162 | 1469.569 / 1463.997 / 1403.596 |
| 全部九次采样中位数（ms） | 1329.503                       | 1463.997                       |
| 候选相对基线             | —                              | +134.495 ms（+10.12%）         |

六轮场景断言均通过。原始 payload／runID／全部采样已追加至 [性能记录](session-image-edit-append-overall-performance.json) 的 `controlledAppComparison`，未替换旧两轮或历史基线。临时证据包括 `comparison-scope.json`、`manifest.json`、`candidate-files.json`、`benchmark-results.json` 和六份 `benchmark-*.txt`。

这是 **App 整体改动的同环境对照**，不是全仓库干净修改前后对照，也不能将差异专门归因于图片追加；候选快照早于本轮焦点修复，**不是最终候选性能签核**。九次采样仍少且有波动；不设机器依赖阈值，不用较快单轮取消退化信号。性能原因定位及最终候选复核仍未完成。

### 新发现及剩余发布门槛

1. **离线恢复间歇失败未闭环。** live 首跑在 `masked-image-edit-live.spec.ts:221` 超时：结果消息已有一条，但没有图片，截图／页面快照明确显示只读 receipt 的失败提示和 reload 按钮。独立复跑 2/2 通过，不等于定位或修复。失败证据保留于 `.tmp/image-release-browser-live-final/`，成功 trace 保留于 `.tmp/image-release-browser-live-repeat/`。尚不能确定是否由焦点修复、网络恢复竞态或既有行为导致；不能称“最终本地所有回归均通过”，也未放宽为自动点 reload 来绕过原断言。
2. **性能**：上述 +10.12% 信号仍需定位；最终代码快照尚未性能签核。历史 +76.71%／+14.05% 两轮继续保留，但不同基线不混合汇总。
3. **桌面**：现有安装包及 `app.asar` 生成于 11 月 26 日，早于追加实现，不能作为本功能候选包。没有构建／安装／启动新桌面包，也没有冷启动、升级、重启后 B 再编辑的正式桌面证据。后续须先确认隔离及授权，不重启用户现用 App／Server。
4. **产品／辅助技术**：完整失权 UI 状态、屏幕阅读器、高对比度、全部缩放、桌面 RTL 标题栏及长期／百卡原生内存验收仍缺。四组键盘和 CSS zoom 不替代这些项目。
5. 未调用真实／付费供应商、修改真实配置／凭证／数据库，未 commit／push／publish；沿用此前隔离服务边界。Core／Server 生产语义未因本轮修改，不无差别重跑无影响的旧专项，也不把旧通过项冒充本轮新执行。

因此：指定 Bun 本地测试门槛已有新通过证据，焦点缺陷有修复和回归；**完整验收不通过，仍不放行**。下文 11 月 27 日及更早阶段的“最新”或最终通过字样均只指当时轮次。

## 实现概要

- 独立 `image-edit-result` 展示消息、durable event 与投影；不伪造 user/assistant/tool，不写 `session_input`，不唤醒助手，模型历史选择及消息转换排除该类型。
- 已验证 PNG 收据与待发布消息一起持久化；事件、投影和 published claim 在事务内提交。消息和事件只存来源引用及说明，不复制图片 Base64 或保存 blob URL。
- 派发任务由全局服务 scope 持有，页面停止等待不撤回已接单任务。相同 ID 的重试不能再次派发；不同确认使用独立 ID。
- 启动消费者只补发已有收据的待发布消息；仅预占而无收据的记录保持 unknown，绝不重新调用供应商。
- 发布时复核原会话的归属及可写状态；不可写时保留待发布，不改投其他会话。删除使用现有级联清理。
- 新增原作用域只读 receipt API，以及消息自身的 sessionID/editID 读取、下载、再编辑入口。GET receipt 不创建任务、不重传遮罩。
- 按持久 seq 及消息自身位置展示，父图无需在当前页；实时事件与历史以稳定消息 ID 合并。历史再编辑使用 `source: { type: "edit", id }`，不把预览 blob 当上传图。
- 弹窗区分“已生成”和“已加入原会话”；恢复队列只在 localStorage 保存不透明请求 UUID。读取失败保留卡片，重新加载只读收据。
- 正式生成数据库迁移 `20261127045540_image_edit_result` 及 Client SDK，未直接编辑生成的客户端文件。

## 已执行测试

所有测试均在对应 package 目录运行，非仓库根目录。

| 目录                                                            | 命令                                                                                                                                                                                                   | 结果                                                                  |
| --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------- |
| `packages/core`                                                 | `bun test test/image-edit-publication.test.ts test/database-migration.test.ts test/session-runner-message.test.ts test/session-history.test.ts test/session-projector.test.ts test/image-edit.test.ts` | 56 pass / 0 fail                                                      |
| `packages/core`                                                 | `bun test test/session-runner.test.ts test/session-runner-recorded.test.ts test/session-runner-model.test.ts`                                                                                          | 154 pass / 0 fail（含本轮新增运行中图片发布隔离测试）                 |
| `packages/core`                                                 | `bun test test/session-runner.test.ts -t "publishing an image during an active turn"`                                                                                                                  | 1 pass / 0 fail；13 expects，另作专项重跑                             |
| `packages/core`                                                 | `bun test test/image-edit-crash.test.ts`                                                                                                                                                               | 3 pass / 0 fail；25 expects，真实子进程强杀并重启                     |
| `packages/server`                                               | `bun test test/image-edit-handler.test.ts`                                                                                                                                                             | 2 pass / 0 fail；包含完整本地 HTTP provider/receipt/重建 handler 链路 |
| `packages/app`                                                  | `bun run test:unit`                                                                                                                                                                                    | 879 pass / 0 fail                                                     |
| `packages/client`                                               | `bun test`                                                                                                                                                                                             | 25 pass / 0 fail                                                      |
| `packages/app`                                                  | `bun x playwright test --config e2e/regression/playwright.image-edit.config.ts`                                                                                                                        | 15 pass / 0 fail；production build，单 worker                         |
| `packages/app`                                                  | `bun x playwright test --config e2e/regression/playwright.image-edit-live.config.ts`                                                                                                                   | 1 pass / 0 fail；production build＋真实本地 V2 Server，单 worker      |
| Core、Server、App、Client、Protocol、Schema、sdk-next、opencode | 各目录 `bun typecheck`                                                                                                                                                                                 | 全部通过                                                              |
| `packages/client`                                               | `bun run generate`                                                                                                                                                                                     | 通过                                                                  |
| 仓库                                                            | `git diff --check`                                                                                                                                                                                     | 通过                                                                  |

### 覆盖证据

- Core：HTTP waiter 中断后全局任务仍继续；并发发布消费者及重复发布只产生一条；plan/撤回/归属变化阻止发布；恢复可写后按提交顺序追加；删除级联；仅预占不造结果；事件重放幂等且不创建本地 claim；事件 ID 被其他业务占用时不假报成功。
- Core：展示消息不改变 `SessionHistory.load`，不增加 `session_input`；相同历史和下一用户输入经实际 `toLLMMessages` 转换后内容/顺序一致。迁移保留旧收据且不自动发布。
- Server：模拟供应商收到的 multipart PNG 字节与原图、遮罩一致；A→B、B→C、A→D 的来源字节正确；重建服务 handler 后再次编辑 B，实际传给本地供应商的是 B 的原始 PNG；历史稳定 ID 和 seq 顺序保留。
- Server：重复确认、reconcile 和只读 receipt 不增加上游调用；两个不同确认并发时各调用一次、各落一条；未确认/坏图/跨会话或工作区来源/无认证读取被拒绝；draft 不发布。
- Server：同一数据库重建 handler/layers 后，仅预占返回 unknown，收据+待发布恢复成功，已提交结果仍返回原 messageID。此处是持久状态及服务生命周期模拟，不是操作系统强杀测试。
- Server：未发送上传图只产生结果消息，不代发原图；等待断开后仍保存收据；期间目标变 plan 只返回 generated，恢复可写后消费者发布且不再次派发；已发布消息处于撤回边界时拒绝读取，恢复后返回同一身份；删除后不可读取；无效供应商结果不新增成功消息。
- App unit：多请求恢复队列隔离、去重与坏 storage 容错；稳定 ID 的 durable replay 合并；图片卡片按自身消息位置显示，来源/回合未加载时仍显示。
- 浏览器：既有编辑工具、遮罩坐标、缩放、撤销、中文说明、键盘和大小图布局回归；LTR/RTL 下 A→B→C、从 A 分支 D、重载后显示顺序、再次编辑 B、实时新卡片、读取失败保留说明并只重读收据。浏览器 API 使用 route fixture，不能等同于浏览器连接真实 Server 的全栈验收；原始字节由独立 Server 测试核对。

本地日志位于 `.tmp/image-append-*`；这些是临时运行输出，不作为需要全部加入版本控制的文件。

## 整体验收复核（2026-11-27，历史结论）

**结论：本地功能回归通过；完整验收不通过，暂不放行发布。** 以下为本次重新执行结果，不用上文历史通过记录替代本轮证据。各组存在重叠，不相加为独立覆盖数量。初始化／PDF 专项不计作本功能或桌面发布通过。

### 本轮变更及边界

- 生产代码未因本轮验收而修改。扩展 `masked-image-edit.spec.ts` 的追加结果测试，并修复测试 worker 的就绪信号竞态：原来 marker 文件存在时 JSON 可能仍在写入，父进程读到半份 JSON；现在先完整写临时文件，再同目录 rename 公布就绪。本轮首跑 receipt 强杀点因此失败，修正 fixture 后整组及独立强杀重跑通过，未改变生产派发或事务行为。
- 新增方向／语言组合：en LTR、en 强制 RTL、ar RTL、zh LTR。每组验证 A→B→C、从 A 分支 D、刷新顺序、历史 B 再编辑的来源 ID、下载文件名、只读收据失败后恢复，以及按钮聚焦后 Enter 打开／Escape 关闭编辑器。四组截图已检查；阿语 locale 的新增文案使用英文 fallback，**不等于阿语翻译或完整辅助功能通过**。未验证完整 Tab 顺序、屏幕阅读器、全部缩放／高对比度及桌面标题栏。
- route fixture 浏览器验证 UI；真实字节、真实 SQLite、HTTP／SSE、投影、恢复、权限和运行中模型隔离由 Core／Server 及 live 浏览器另行验证。两类证据不混称。真实本地 Server fixture 仍不是完整 legacy Server 或桌面候选包。
- 仅使用隔离测试数据和本地合成供应商，未调用真实／付费图片或模型供应商，未重启用户现用 App／Server、安装包、修改真实配置／凭证／数据库或提交发布。Server 测试曾输出 ripgrep GitHub 下载地址，不把本轮描述为完全无外网活动。

### 重跑结果

| 范围                                                          | 运行时／结果                                                                              | 原始日志（仓库根目录 `.tmp/`）              |
| ------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ------------------------------------------- |
| Core 发布、迁移、历史、消息、强杀及三个 runner 回归，共十文件 | Bun 1.3.14：**235 pass / 0 fail，908 expects**                                            | `image-overall-core-1314.txt`               |
| Server handler＋三个同 HTTP 派发强杀点                        | Bun 1.3.14：**5 pass / 0 fail，208 expects**                                              | `image-overall-server-fixed-1314.txt`       |
| Server 三个强杀点再次独立执行                                 | Bun 1.3.14：**3 pass / 0 fail，55 expects**                                               | `image-overall-server-crash-repeat.txt`     |
| App 恢复队列／reducer／timeline rows 三文件                   | Bun 1.3.14：**16 pass / 0 fail，42 expects**                                              | `image-overall-app-targeted-1314.txt`       |
| App 全量 unit                                                 | Bun 1.4.3：**881 pass / 0 fail，3487 expects**                                            | `image-overall-app-143.txt`                 |
| App browser-unit 重跑                                         | Bun 1.4.3：**240 pass / 2 skip / 0 fail，1058 expects**                                   | `image-overall-app-browser-unit-repeat.txt` |
| Client 全量测试                                               | Bun 1.4.3：**25 pass / 0 fail，119 expects**                                              | `image-overall-client.txt`                  |
| Production 编辑器／追加浏览器                                 | Chromium：**17 passed**                                                                   | `image-overall-browser-final.txt`           |
| Production 真实本地 Server 浏览器                             | Chromium：**2 passed**，含分页离线、附件清空后历史再编辑、四张大 PNG 下载及 Blob URL 释放 | `image-overall-browser-live.txt`            |
| 四组语言／方向追加场景再次执行                                | Chromium：**4 passed**，是前述 17 项的子集                                                | `image-overall-browser-cards-repeat.txt`    |

Core、Server、App、Client、Schema、Protocol、sdk-next、opencode 八包各目录 `bun typecheck` 通过；App `bun run typecheck:e2e:image-edit`、本轮测试文件 Prettier 及 `git diff --check` 通过。日志为 `image-overall-*-type*.txt`、`image-overall-test-format.txt` 和 `image-overall-diff-check-final.txt`。未再次修改公共协议或手改生成客户端。

首轮 browser-unit 为 223 pass / 2 skip / 1 fail：`dialog-mcp-v2-ownership` 初始化 hook 约 20 秒超时；该文件独立执行及全套重跑通过，保留 `image-overall-app-browser-unit.txt` 和 `image-overall-mcp-isolated-path.txt`，不将首次失败抹去或认定根因已解决。两项 skip 不计为通过。新增浏览器测试首次尝试在弹窗打开时断言背景卡片链接的可访问角色而失败；已将背景下载断言移到开窗前，未修改生产模态行为。

### Bun 1.3.14 阻塞项

按包内 script 等价参数直接运行指定二进制，本次全量为 **545 pass / 26 fail / 19 errors，2718 expects**，日志 `image-overall-app-1314.txt`。包含 `directory mismatch`、错误解析至 `react/jsx-dev-runtime`、后续模块导出错误，以及 i18n parity 的 5 秒超时；不能把所有失败一概归为同一原因。i18n 文件独立重跑 **5 pass / 0 fail，995 expects**（仍打印 directory mismatch），日志 `image-overall-i18n-isolated-1314.txt`。

最小复现 `.tmp/image-bun-jsx-repro/` 不引用本功能：基础 tsconfig 使用 `solid-js`，测试 tsconfig extends 后覆盖为 `solid-js/h`，测试导入 `solid-js/h/jsx-runtime` 的 `jsx` 并渲染 `<div />`，使用相同 happydom preload。隔离目录通过 junction 解析工作区现有 solid-js。相同命令／配置下 1.4.3 为 **1 pass / 0 fail**，1.3.14 为 **0 pass / 1 fail / 1 error**，打印 directory mismatch 并错误寻找 React runtime；日志 `image-overall-bun-minimal-{143,1314}-fixed.txt`。`git show dev:packages/app/tsconfig.test.json` 确认 dev 同样配置 `solid-js/h`；**没有运行干净 dev 全量，不能声称已证明全部为基线问题**。

复现命令（Windows cmd；目录 `.tmp/image-bun-jsx-repro`）：

```text
..\bun-1.3.14\bun-windows-x64\bun.exe test --tsconfig-override ./tsconfig.test.json --conditions=browser --preload ../../packages/app/happydom.ts ./jsx.test.tsx
bun test --tsconfig-override ./tsconfig.test.json --conditions=browser --preload ../../packages/app/happydom.ts ./jsx.test.tsx
```

这证明存在独立于图片追加代码的指定运行时／配置兼容性复现，不代表全部失败已定因或指定版本门槛可豁免。需 CI／干净环境复核、修复或明确兼容性决策；此前试用 JSX flag 的命令实际启动系统 1.4.3 子进程且超时，`image-overall-app-jsxflag.txt` **不计为指定版本通过证据**。

### 性能复核：保留退化信号，不判无回退

两次均为 production 构建、Chromium、单 worker、各三次采样、串行运行同一 `prompt-directory-benchmark.spec.ts`。完整数字及 runID 见 [本轮原始指标](session-image-edit-append-overall-performance.json)，没有替换旧基线或删除慢的一轮。

| 指标                                | 早前修改前基线                 | 本次首轮                       | 本次独立重跑                   |
| ----------------------------------- | ------------------------------ | ------------------------------ | ------------------------------ |
| session/composer 就绪三次采样（ms） | 1725.700 / 1173.564 / 1353.937 | 2392.581 / 1954.334 / 2634.636 | 1925.650 / 1502.998 / 1544.210 |
| 中位数（ms）                        | 1353.937                       | 2392.581                       | 1544.210                       |
| 相对历史基线                        | —                              | +76.71%                        | +14.05%                        |

日志 `image-overall-performance.txt`、`image-overall-performance-repeat.txt`。两次的场景完成断言通过，但**不是性能放行**。本次没有同环境干净修改前对照，工作区也叠有其他既有改动，不能将差异归因于图片追加；同时样本少且波动大，不能以较快的重跑宣称无回退。需要后续受控前后对照及必要的 trace 定位，当前为未闭环风险。

真实 Server 的四张 2048×2048 PNG 每张 4,862,039 字节，本轮提交至解码就绪约 **3072 / 2124 / 2933 / 2135 ms**，滚动往返约 **214 ms**。GC 后 JS used heap：初始 **12,717,224**、四卡 **13,582,412**、切换至不同历史会话 **16,458,920** 字节；四卡 URL 释放断言通过。数字包含自动化操作／断言成本，切换后内容不同，没有大图修改前基线或长期样本，不据此认定泄漏／无泄漏，也没有覆盖 RSS、GPU、原生 Blob 或百卡 soak。

### 放行判定及后续门槛

1. **本地功能层：通过。** 在隔离合成供应商范围内，持久提交、原会话追加、分支原图、幂等／崩溃恢复、历史分页／离线恢复、权限边界和模型执行隔离有对应证据；不扩展为真实供应商质量／计费保证。
2. **完整验收／发布：不通过，暂不放行。** 指定 Bun 1.3.14 App 全量仍失败，性能退化信号未闭环；桌面候选包冷启动／升级／重启后再编辑、完整产品失权 UI 状态和辅助技术矩阵未验收。
3. 后续先在干净环境处理指定运行时失败、做受控 production 性能前后对照；候选桌面包验收需另行授权，不擅自安装或重启现用服务。真实供应商验证同样需授权，不能以本地 synthetic PNG 代替。

上文各阶段记录与下文旧性能数字作为历史证据保留；状态以本节最新结论为准。

## 本轮补充验收

### 真实本地 Server＋production 浏览器

可复现入口：`packages/app/e2e/regression/playwright.image-edit-live.config.ts`。配置自动构建 production UI，再以测试 preload 启动 `packages/server/test/fixture/image-edit-acceptance.ts`；默认监听独立 `127.0.0.1:3029`，可用 `IMAGE_ACCEPTANCE_PORT` 改端口，端口已被占用时不会复用或停止现有服务。测试结束由 Playwright 清理该测试服务。

- 图片编辑、收据读取、会话历史和事件使用实际 `createRoutes`、数据库和投影，不用浏览器 fixture 代替响应。本地供应商记录实际 multipart image/mask 字节，除图片编辑以外的供应商请求一律拒绝并记录。
- standalone V2 router 不提供的少量 legacy UI 启动接口由 fixture 返回空对象/数组（配置、资源、MCP、认证列表、skill/command/LSP/formatter），因此仍不是完整 legacy Server 或桌面集成验收。
- A→B，刷新页面后从历史 B→C，再从 A→D；三张结果卡片说明顺序正确，本地供应商收到的 image 字节依次为 A、B、A。原图及后续结果均保留。
- 第四次请求在本地供应商已接单后挂起；关闭弹窗并切到另一会话，再释放供应商响应。结果仅加入原会话，其他会话不显示旧图；回到原会话可见第四张结果。
- 从真实 composer 未发送附件 A 编辑得到第五张结果；附件仍在输入框，历史没有代发 A。没有承诺刷新后恢复未发送附件。
- 在请求抵达 Server 之前中断网络并关闭弹窗，没有“已加入”提示，供应商调用数仍为 5。此处是确定未接单的故障注入，不是对所有传输竞态的穷举。
- 第六次实际请求先由 Server 成功提交，浏览器仅丢弃 HTTP 成功响应；点击“Check the same request”恢复原结果，卡片总数为 6，供应商调用仍为 6，不重复生成。
- 刷新后中断一次真实 receipt GET；在 RTL 文档方向下保留失败卡片及说明，点击“Reload saved image”恢复图片，只读重载不增加供应商请求。包含英文、阿语及数字的混合说明，截图已人工检查；不等于完整 RTL locale/辅助技术矩阵验收。
- 最终数据库消息为原始 user、assistant 加六条 `image-edit-result`；`session_input` 与 seeded baseline 完全相同，未产生额外助手/工具消息。供应商 `unexpected` 为空；浏览器外网请求被阻断，无外部图片/模型请求。

日志：`.tmp/image-acceptance-live-browser.log`（最终运行 1 passed，约 1.3 分钟）。截图：`packages/app/e2e/test-results/image-edit-live.png`。测试源码：`packages/app/e2e/regression/masked-image-edit-live.spec.ts`。

### 助手实际运行期间的隔离对照

新增 `packages/core/test/session-runner.test.ts` 中 `publishing an image during an active turn neither wakes the runner nor changes its next stream request`：

- 两个独立会话执行相同的首个用户输入、模拟 LLM 回答和下一用户输入；通过 gate 在实际 runner 的首个 `llm.stream` 执行期间暂停，其中一个会话真实发布图片结果，另一个不发布。
- 记录 `SessionExecution.wake`：发布期间及后续显式 resume 后均无额外 wake；发布前后 `session_input` 完全相同。每个会话恰两次 `llm.stream` 请求，不多出供应商回合。
- 捕获并比较两次实际 LLM 请求的消息内容、角色、顺序、metadata 和 system。只排除独立会话必然不同的随机 message ID，其余消息字段比较通过。测试使用现有可控 LLM 服务，不调用真实模型。
- 最初直接比较独立会话随机 ID 导致测试断言失败；修正为上述内容对照后，专项 1/1 以及完整 runner 回归 154/154 均通过。不是修改产品逻辑来消除差异。

日志：`.tmp/image-acceptance-runner-isolation.log`、`.tmp/image-acceptance-runner-regression.log`。

### 持久边界的真实进程强杀恢复

`packages/core/test/image-edit-crash.test.ts` 启动独立 Bun worker，在持久边界写入 marker 后由父进程 `SIGKILL`，随后新建进程打开同一个临时 SQLite 文件并启动真实发布消费者：

| 强杀前状态                                                             | 重启后的断言                                                            |
| ---------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| 仅 reservation，无 result                                              | 保持无收据、published=0、无结果消息、无输入记录                         |
| 已有 receipt＋pending message，尚未发布                                | 恢复可写后消费者发布一次，原 PNG 字节保留，只有一条结果消息，无输入记录 |
| `publication.publish` 已返回提交的 messageID，但 worker 未返回业务响应 | 保持原 editID/messageID/PNG、一条结果消息、published=1，无输入记录      |

这是**真实 OS 子进程终止＋真实 SQLite 重开＋真实消费者恢复**；强杀前 reservation/receipt 由 worker 构造，不经过 HTTP/provider 派发，receipt 边界使用 plan 暂停发布。该组预置状态测试自身不能证明“一次真实 HTTP/provider 请求在指定事务后被强杀仍恰调用一次”；此项现由下节同链路测试另行补齐。两组测试均不等于断电或 SQLite 提交中途故障测试。HTTP 已提交但响应丢失的 UI 恢复另由上述浏览器用例覆盖。

日志：`.tmp/image-acceptance-process-crash.log`（3 pass、0 fail、25 expects）。Core、App、Server 的新增测试/fixture 均再次 `bun typecheck` 通过，日志为 `.tmp/image-acceptance-{core,app,server}-types.log`。

### 同一 HTTP 派发链路精准强杀（本次补齐）

新增 `packages/server/test/image-edit-dispatch-crash.test.ts` 和独立 worker `test/fixture/image-edit-dispatch-crash-worker.ts`。父进程持有本地模拟供应商，worker 持有真实 HTTP Server、派发服务、SQLite、投影及启动恢复消费者。实际 POST 请求送入 worker，供应商记录原图、遮罩及 prompt 字节；没有预置 reservation 或 receipt。

| 强杀边界                                      | 门控与强杀前核验                                                                       | 重启断言                                                                 |
| --------------------------------------------- | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| 供应商已接单、尚无收据                        | 本地供应商挂起响应；数据库只有 reservation、result 为空、published=0                   | receipt 为 unknown；reconcile 及原请求重试均 409；无成功消息、无输入记录 |
| 收据及 pending message 已持久化，事件尚未发布 | 测试层只在 image-result 的真实 `EventV2.publish` 调用前挂起；核验原 PNG 及 published=0 | 无门控新进程自动发布一次；保留 editID/messageID/PNG                      |
| 事件、投影及 claim 已提交，HTTP 尚未返回      | 测试层在真实 `EventV2.publish` 返回之后挂起；核验 published=1                          | 保留原消息身份及 PNG；无重复消息                                         |

每个 worker 均由父进程通过其持有的子进程句柄 `SIGKILL` 后等待退出；新进程重开同一个临时数据库。两次只读查收据、两次 reconcile 及一次原请求重试后，每个用例供应商实际调用仍恰为一次；有收据的边界最终恰一条 `image-edit-result`，所有用例均无 `session_input`。测试结束回收所属子进程及本地供应商，不按旧 PID 清理其他进程。

此处使用真实派发实现和真实本地 HTTP，但供应商响应仍为 synthetic PNG；不是付费供应商、断电或事务提交中途故障验收。门控只存在测试 fixture，不修改生产派发或事务代码。

### HTTP 分页与 SSE 断线恢复（本次补齐）

扩展 `packages/server/test/image-edit-handler.test.ts`，在来源 A、结果 B 之后追加三组无关 user/assistant 投影，再以 `Bun.serve` 暴露真实 router，通过 loopback socket 发起 HTTP 请求：

- 最新三条消息中不含 A/B；以每页三条遍历升序消息 cursor，验证跨页 seq 顺序、稳定 ID 无重复、A→B→C/A→D 保持提交顺序，尾部仍是无关对话。另验证降序 next/previous 往返返回同一页。
- 不加载父图所在页也能从 B 再编辑，实际 multipart image 字节为 B；SSE 断开后从 A 分支的 multipart 字节为 A。只读收据返回相同结果，不增加供应商调用。
- 从持久尾部 seq 订阅 SSE，取得第一条图片事件后断开；断线期间再提交第二条结果，重连使用 `after` 取回第二条事件，其完整内容与 history 接口一致。
- durable history 每页一条时首条 `hasMore=true`、后一条 `hasMore=false`；与在线及重放 SSE 事件逐字段一致。最新 HTTP 消息页仍恰为这两条新结果，输入列表不变。
- 待输入快照的 `sequence` 会随任何 durable 会话事件推进，因此只比较其 `inputs`，不把 sequence 增长误判为产生新输入。持久表不增输入的断言另由 Core、浏览器和进程强杀测试覆盖。

这是 Server 的真实 HTTP/SSE 协议验收，不是浏览器离线重连/分页滚动的端到端测试。App 稳定 ID 重放合并仍由既有 reducer 单测覆盖，未用测试自建合并算法代替产品验证。

### 最终收尾重跑

新增测试及 fixture 格式化后再次执行：

- Core：原六个专项文件加 `test/image-edit-crash.test.ts` 合并运行，**59 pass / 0 fail，209 expects**。
- Server：`test/image-edit-handler.test.ts`，**2 pass / 0 fail，126 expects**。
- App：`bun run test:unit`，**879 pass / 0 fail，3476 expects**。
- Core、Server、App 各目录 `bun typecheck` 再次通过；`git diff --check` 通过（仅现有 Windows 换行提示）。
- 日志：`.tmp/image-acceptance-final-{core,server,app}.log`。已确认独立验收端口 3029 无监听；没有停止用户其他服务。工作区保留实现和测试改动，未提交或发布。

### 本次继续验收的最终重跑

- `packages/server`：`bun test test/image-edit-handler.test.ts test/image-edit-dispatch-crash.test.ts` → **5 pass / 0 fail，212 expects**；含三个实际派发强杀点及 HTTP/SSE 分页恢复。
- `packages/server`：`bun typecheck` → 通过。
- `packages/core`：七个发布/迁移/历史/消息专项 → **59 pass / 0 fail，209 expects**。
- `packages/core`：三个 runner 回归文件 → **154 pass / 0 fail，580 expects**。
- 本次仅增加或扩展 Server 测试与验收记录，未修改产品运行时代码；此前 production 浏览器及 App 单测结果见上文，本次未重新执行浏览器套件。
- 日志：`.tmp/image-acceptance-http-final.log`、`.tmp/image-acceptance-http-types.log`、`.tmp/image-acceptance-round2-core.log`、`.tmp/image-acceptance-round2-runner.log`。

## Production 性能对比

### 继续验收：浏览器分页、离线、清空附件与大图多卡

在同一 production UI＋真实本地 V2 Server 入口扩展验收，最终命令仍为 `bun x playwright test --config e2e/regression/playwright.image-edit-live.config.ts`，**2 passed，约 1.5 分钟**。

- 清空未发送附件后刷新，原编辑结果仍能从历史打开；随后在分页及离线恢复之后，从该历史结果再次提交编辑。供应商第九次实际收到保存结果 B 的 PNG 字节，而非已清空的附件/blob；恰九条结果，`session_input` 不因这些编辑增加。
- fixture 通过真实 durable events 追加 14 组无关对话，最新消息页不含原图 A；滚轮上滚触发真实 cursor 请求，旧页的 A/B 可用，从 B 提交编辑的 multipart 原图字节仍是 B。没有修改产品分页大小或 mock 历史响应。
- 下一请求在供应商已接单时令浏览器 context 离线，关窗后由独立 APIRequestContext 释放本地供应商。数据库结果提交后恢复联网，页面不刷新即出现恰一张结果；再刷新仍恰一张，供应商调用不重复。断线前后输入比较以追加无关对话后的快照为基线，因为 seed 的 Prompted 本身会合法创建输入记录。
- 独立浏览器 context、另一会话执行大图链：四张 2048×2048、每张 **4,862,039 字节（约 4.64 MiB）**的真实 PNG 收据，经实际上传/编辑/读取/投影链路显示。每次发送的 multipart 图片字节核对一致，下载内容逐字节一致，首尾卡片可滚动进入视口。
- 在不重载文档的侧栏会话切换后，四个结果卡片实际 URL 均被 `URL.revokeObjectURL` 释放。测试仅包装浏览器 URL API 记录 performance mark，仍调用原实现，不替代卡片或网络逻辑；不声称所有无关 URL 或长期内存均已验证。
- 提交至图片解码就绪四次采样约 **2704 / 2158 / 1692 / 1651 ms**；滚动往返约 **142 ms**，含 Playwright 操作及断言开销，不是 FPS、纯网络或纯解码时长。GC 后 JS used heap：初始约 **12.11 MiB**，四卡约 **12.98 MiB**，切至另一个已有历史的会话约 **15.61 MiB**。后者加载了不同内容，不能据此判定泄漏或无泄漏；没有测 renderer RSS/GPU/全部原生 Blob 内存。
- 原始结构化结果存 [session-image-edit-append-large-performance.json](session-image-edit-append-large-performance.json)。这是四卡单轮负载实测，无大图修改前基线，不作为统计性能回归结论；长期 soak、百卡负载和完整本机内存测量仍未覆盖。

日志：`.tmp/image-acceptance-remaining-live.log`。新增测试也纳入 `e2e/tsconfig.image-edit.json`；App、Server 的 `bun typecheck` 及 `bun run typecheck:e2e:image-edit` 通过；Bun 1.4.3 App 单测重跑 **879 pass / 0 fail，3476 expects**。日志为 `.tmp/image-acceptance-remaining-{app-unit,app-types,fixture-types,e2e-types}.log`。本轮只改测试、fixture、专项类型检查范围和证据文件，未改产品运行时代码。

### 仓库 Bun 1.3.14 兼容性验收

下载官方便携版到 `.tmp`，所有下述测试直接执行绝对/相对路径对应的 **1.3.14 二进制**，在 package 目录运行，不通过可能重新解析系统 Bun 的 `bun run` 子命令冒充旧版本结果。

| 范围                                                   | 结果                                                 |
| ------------------------------------------------------ | ---------------------------------------------------- |
| Core 七个发布/迁移/历史专项                            | **59 pass / 0 fail，209 expects**                    |
| Core 三个 runner 回归文件                              | **154 pass / 0 fail，580 expects**                   |
| Server handler＋实际派发三边界强杀                     | **5 pass / 0 fail，212 expects**                     |
| App 图片恢复队列、V2 reducer、timeline rows 三文件     | **14 pass / 0 fail，31 expects**                     |
| App 全量单测，按 package script 等价参数直接执行       | **544 pass / 25 fail / 19 errors**，重跑仍同样失败   |
| 单独既有 `src/components/dialog-release-notes.test.ts` | **0 pass / 1 fail / 1 error**，复现同类 JSX 加载故障 |

App 全量及独立 JSX 测试先报告 `Internal error: directory mismatch for directory "D:\\opencode\\packages\\app\\tsconfig.test.json"`，随后出现 `Cannot find module 'react/jsx-dev-runtime'` 等模块/导出加载错误。将 `--tsconfig-override` 改为绝对路径后仍为 544 pass / 25 fail / 19 errors。当前配置本应使用 `solid-js/h`；这是本地指定运行时的实际失败，**尚未根因定性为 Bun bug 或本功能缺陷，也未证明干净 dev 基线是否同样失败**。未安装 React、改 JSX 配置、降级依赖或放宽断言以消除失败。Bun 1.4.3 相同 App 全量测试为 879/879，通过不能代替指定版本放行。

复现命令（Windows cmd，目录 `packages/app`）：

```text
..\..\.tmp\bun-1.3.14\bun-windows-x64\bun.exe test --tsconfig-override ./tsconfig.test.json --conditions=browser --only-failures --preload ./happydom.ts ./src
```

日志：`.tmp/image-acceptance-bun1314-{core,runner,server,app-targeted,app,app-repeat,app-jsx,app-absolute}.log`。先前经便携版 `bun run test:unit` 的探测实际子进程显示 1.4.3，已被直接执行 1.3.14 的日志替代，不计为旧版本通过证据。指定版本的 CI/干净环境复核及失败根因处理仍是发布阻塞项。

### 既有 session/composer 基准

命令（`packages/app`）：

```text
bun x playwright test --config e2e/performance/playwright.config.ts timeline/prompt-directory-benchmark.spec.ts
```

前后均为 production build、单 worker，各三次采样，串行运行。结构化原始结果见 [session-image-edit-append-performance.json](session-image-edit-append-performance.json)。

| 指标                        | 修改前                            | 修改后                            | 差异                 |
| --------------------------- | --------------------------------- | --------------------------------- | -------------------- |
| session/composer 就绪中位数 | 1353.937 ms                       | 1371.317 ms                       | +17.380 ms（+1.28%） |
| 三次采样                    | 1725.700 / 1173.564 / 1353.937 ms | 1396.715 / 1371.317 / 1243.386 ms | —                    |

两次测试均通过。样本量小，不能据此声称无性能回退或存在稳定回退；此基准只衡量既有会话与输入框就绪，未量化多图片卡片或大 PNG 收据传输性能。build 仍报告现有动态/静态 import、重复 sourcemap 和较大 chunk 警告。

## 完整门槛对照与剩余项

| 方案第四节门槛       | 本轮状态                                                                                                 | 剩余证据                                           |
| -------------------- | -------------------------------------------------------------------------------------------------------- | -------------------------------------------------- |
| 主流程与分支         | 本地通过：真实 Server/UI 字节、刷新后历史 B 再编辑；Server 重建后原 B 字节已验证                         | 桌面候选包重启后再编辑                             |
| 重试和并发           | Core/Server 幂等、并发、重放通过；浏览器响应丢失后不重派通过                                             | 候选包交互烟测                                     |
| 关窗边界             | 本地通过：确定未接单不假报、接单后关窗切会话仅写原会话                                                   | 桌面传输竞态烟测                                   |
| 崩溃和响应丢失       | 预置状态及同一真实 HTTP 派发链路的三边界强杀均通过；反复重试供应商仍一次；UI 丢响应恢复通过              | 桌面候选包烟测；断电及事务提交中途故障不在已测范围 |
| 会话边界             | Core/Server 草稿、未确认、失败、坏图、跨 scope、删除通过                                                 | 完整产品 UI 状态矩阵                               |
| 未发送附件及权限变化 | composer 附件保留及清空刷新后历史再提交通过；Core/Server plan/撤回/归属/删除边界通过                     | 候选包操作；全部失权策略产品状态                   |
| 历史与运行中会话     | seq/混排、runner 隔离、HTTP/SSE 分页重放及浏览器分页离线组合通过；四张大 PNG 下载/滚动/卡片 URL 清理通过 | 长期/百卡负载、完整原生内存测量及候选包烟测        |

此外，桌面候选安装包、真实 GUI 冷启动/升级及真实供应商链路尚未验收；未经授权不执行付费调用或发布。完整 RTL locale/辅助技术矩阵仍需完成。**Bun 1.3.14 App 全量单测已执行但失败**，需在 CI/干净基线确认根因并解决或取得明确兼容性决策，不能将此项标为已通过。

因此本记录不宣称方案第四节所有门槛已经通过，不应据此直接安排发布。


## 资源风险、普通会话矩阵与新桌面候选补验（2026-11-28，追加记录）

**结论：完整验收仍不通过，不放行发布。** 本轮没有修改生产源码；补充的是缩减 production 性能对照、100 周期资源诊断和新桌面候选隔离小图链路。此前失败、数据和结论保留，本节不追溯改写旧门槛状态。

### 普通会话 production 对照

App 基线来自 HEAD `5ffc955a5810a1da8fd3d6b04b87844393356959`，候选为当前脏工作区；依赖、非 App 包和 harness 共享，**不是全仓 clean 基线，也不能只归因于本功能**。固定 baseline/candidate/candidate/baseline 顺序，四轮各四场景，串行、零重试，trace/video/profiles 关闭。旧矩阵首次 cwd 失败、第二版旧控件 locator 超时及部分 streaming 样本保留；调查后另行登记缩减 v3，不将失败样本混入成功矩阵或隐去。

| 指标（中位数，ms） | baseline | candidate | 变化 |
| --- | ---: | ---: | ---: |
| session/composer readiness（每侧 6 fresh-context 样本） | 1376.242 | 1303.075 | -5.32% |
| retained-layout streaming 初始内容（每侧 2 样本） | 1266.290 | 1186.377 | -6.31% |
| V2 review closed 初始内容（每侧 2 样本） | 826.632 | 832.581 | +0.72% |
| V2 有 diffs、review closed 初始内容（每侧 2 样本） | 1081.365 | 710.925 | -34.26% |
| retained-layout streaming 长任务总时间 | 778.5 | 1309.0 | +68.14% |
| V2 review closed 长任务总时间 | 1089.0 | 2125.5 | +95.18% |
| V2 有 diffs、review closed 长任务总时间 | 1350.5 | 1886.5 | +39.69% |

16 个可执行场景完成不等于性能签核。三种 streaming 的观察窗口 rAF gap P95 均增加（+5.81%、+8.14%、+5.38%），不能称为 FPS；完成时间变化约 +0.94%、-0.28%、-0.07%，但供应商 delta 为合成配速，不能证明完整渲染吞吐稳定。每侧仅两个 streaming 样本，不作显著性或 feature-only 回退归因。titlebar tab switching、review-open／active-file-switch 仍未覆盖：当前两侧源码不再提供旧 benchmark 所需的 tab strip／Toggle review 控件，未以跳过或降断言冒充通过。

### 四卡同文档 100 周期资源诊断

默认 Chromium 147.0.7727.15；四张 2048×2048 PNG **内容相同、收据不同**，同一文档在结果会话／空控制会话往返并打开关闭编辑器。402 条原始记录包含范围声明、初始返回及 100×4 阶段，起终采样约 **469.384 秒**。每阶段强制 GC，存在 CDP／OS／生命周期探针扰动，不是自然运行或小时级 soak，更不是百张不同图。

| 返回控制会话时 | 起点 | 第 100 轮 | 增量 |
| --- | ---: | ---: | ---: |
| renderer GC 后 JS heap（MiB） | 14.259 | 18.694 | +4.435 |
| renderer WorkingSet64（MiB） | 610.418 | 925.730 | +315.313 |
| renderer PrivateMemorySize64（MiB） | 235.727 | 341.535 | +105.809 |

100 次返回检查的结果活动 Blob URL 均为 0。**这只支持已测 URL 生命周期清理，不能证明原生立即释放、无额外泄漏或长期有界。** WorkingSet64 是 Windows 工作集而非 RSS，也非图片独占；heap／private bytes／allocator／GPU 可能重叠，不能相加。此前独立纯图复现、缓存条目替换和 GPU dump 语义仍有效，但不能替代实际 GPU 驻留归因及产品资源策略。

### 新桌面候选：隔离启动与实际追加小图烟测

从当前候选构建并运行 win-unpacked，不安装、不替换现用版本。Electron 42.3.3／Node 24.15.0／Chrome 148.0.7778.218；App／CLI 1.0.8。通过启动 inspector 在应用模块执行前提供独立 userData、home、appData、sessionData、logs、crashDumps、环境／服务／数据库／默认服务器／单实例空间，并抑制 protocol 注册；外网由无效代理及 renderer 请求过滤阻止，只用 loopback 合成供应商。**这不是无插桩冷启动／安装升级验收。**

已完成启动 readiness（可见且可编辑 composer，不以空白 body／窗口出现算通过）、preload Blob 字节 IPC、native zoom 冒烟。最终 desktop-edit-v4 整轮退出码 0：从未发送附件 A→B，再从历史 B→C，页面刷新后仍有两张结果、A 仍在输入框；供应商收到的底图原字节依次等于 A、B；HTTP 历史仅两条 image-edit-result，seq 为 1、2，C 引用 B 的 editID。退出后以只读方式检查隔离数据库：**session_input 为 0，session_message 仅两条 image-edit-result**。保留 Electron contentTracing（8138 events），不将该 trace 视为性能对照。

最终图仅 128×64 PNG、synthetic paste（不是 OS picker／原生剪贴板），只做页面刷新，未做应用重启再编辑、A→D 分支、桌面关窗／响应丢失竞态、完整失权 UI、辅助技术、native desktop baseline/candidate 性能或大图长期内存验收。

失败原样保留：早期路径 probe 的 Failed to get appData path／可见弹框；v1 MemoryRouter 不兼容的 URL 导航；v2 配置误放子目录导致 model 未配置、paint 控件不可用；v1/v2 超时后仅按核实路径和命令行清理隔离 daemon PID；v3 图像场景通过但 harness 提前退出导致整轮 exit1，不能改算整轮通过。v4 修正 teardown 后独立通过，不覆盖上述失败。启动 404、health abort、缺 app-update.yml、deprecated console／canvas 警告保留，**不称为干净启动**。

末次进程检查仍能核实正在使用的 Koda 主 PID 17704 及其路径／命令行；隔离候选和本轮端口不再存活。未按进程名批量终止、重启现用 App／Server、安装替换、调用付费供应商、提交／推送／发布。

### 证据与剩余阻塞

- 持久证据：`specs/evidence/image-risk-followup-20261128/summary.json`、`hashes.json`；102 份 SHA256 清单覆盖所复制的原始日志、harness、trace、截图、逐阶段 JSONL、失败记录与摘要。完整隔离 profiles／数据库／build 仍在 `.tmp/image-risk-20261128/`，未声称全部复制归档。
- 三份 performance JSON 仅新增 resourceRiskDesktopFollowup；逐字段校验删除该字段后仍与本轮修改前相同，历史失败和性能结论未改写。
- 发布阻塞仍是：长期／不同图片的原生资源上界与权限安全策略、未完成的普通会话场景及已观察到的长任务不利变化、桌面完整边界／重启／性能、失权 UI／RTL／辅助技术矩阵。**不以 smoke、URL revoke 或短期 plateau 代替上述门槛。**


## 2026-11-29 诊断留存修复与桌面分支补验（追加记录）

**完整验收仍未通过，不放行发布。** 本轮仅修复性能 harness 的证据留存，不改生产源码；1112 个既有源码 SHA256 与前轮快照一致。报告日期采用会话日期 2026-11-29，原始进程 UTC 时钟仍显示 2026-11-28，未改写原始时间。

- 确认并修复诊断缺口：opt-in CPU profiler 此前只输出前 40 项聚合摘要，完整节点／调用路径／采样／时间未保存。现在每次完成采集时写独立、独占创建的 .cpuprofile；默认 profiling 仍关闭，可用 TIMELINE_CPU_PROFILE_DIR 指定输出目录。新增真实文件读写回归覆盖冷帧／原始计时完整保留、重复采集不覆盖；README 补充使用方式。
- Bun 1.3.14 性能工具单测 **45 pass／0 fail，78 expects**；App 的 bun typecheck、bun run typecheck:e2e 均通过。另完成两次 production Chrome trace 场景和两次独立完整 CPU profile 场景；都是 320 history turns、40 deltas、throttle1，串行零重试。候选／基线 trace 组长任务时间 **1234／1257 ms**，完整 CPU profile 分别 **1518／1422 nodes、16661／16631 samples**。这是短窗口插桩诊断，不能推翻前轮 160-delta 的 +68.14%／+95.18%／+39.69%，也不构成性能放行。映射到 Solid store、rows、Equal／Hash、DOMPurify 等共享热点，尚不足确定此前差异根因；未盲改全局缓存／隐藏 DOM／reload 策略。trace 的嵌套事件总时间会重叠，不能相加。
- 桌面隔离补验两轮，后一轮使用四份不同颜色 PNG 输出并逐份核对下载原字节：**A→B、B→C、刷新后 A→D、刷新后 B→E**，供应商底图依次精确等于 **A、B、A、B**；4 条结果 durable seq 1—4，C／E 的 source 指向 B，D 与 B 同属上传 A，未发送附件 A 保留。两个隔离数据库只读检查均为 **session_input=0、4 条 image-edit-result**。复用前轮已构建新候选，不安装或替换现用版本。
- 桌面仍仅 128×64 PNG、synthetic paste、本地合成供应商、启动 inspector 隔离及页面 reload；**未做应用重启再编辑**、原生 picker／剪贴板、大图长期内存或完整传输竞态／失权／辅助技术矩阵。前轮启动错误与失败结论不变。末次进程／端口检查未见隔离候选残留，现用 Koda 主 PID 17704 仍在；未重启现用 App／Server、修改真实配置／数据／凭证、付费调用、提交／推送／发布。
- 初次离线 source-map 分析因 @jridgewell/trace-mapping 不可直接解析而失败，原日志保留；改用 Node 内建 SourceMap 成功，未安装依赖。Chrome trace 按 gzip 无损归档，清单同时保存原始及压缩 SHA256，解压后核对一致。旧归档与三份性能 JSON 历史字段不改写。

证据：[summary.json](evidence/image-diagnostics-20261129/summary.json)、[hashes.json](evidence/image-diagnostics-20261129/hashes.json)；完整临时 profiles／数据库仍在 .tmp/image-risk-20261129。本轮未确认新的图片追加生产缺陷；剩余阻塞仍包括原生资源长期／不同图片与 GPU 驻留归因、完整普通会话性能及长任务差异、桌面应用重启／边界／性能，以及失权 UI／RTL／辅助技术。不能把本次 smoke 或诊断工具修复视为关闭发布门槛。

## 2026-11-29：隔离桌面进程重开与删除原会话（追加）

- 上轮候选在同一隔离 profile 中创建 B、C、D；退出后启动另一主进程和服务进程，自动回到原会话。旧三条历史不变，未发送 A 可见，启动没有编辑派发；从 B 生成 E，供应商仅收到一次 B 原始 PNG，E 下载字节正确，父引用为 B 的 editID。只读数据库为四条结果、零 session_input。首段 App exit 0，但驱动因隔离后台 CLI 留存超时；核验路径、命令行和 PID 后单独清理，未把首段驱动记为无条件通过。
- 发现生产缺陷：外部删除正在编辑结果图的原会话，时间线卡片已卸载、其 Blob URL 已失效、供应商没有新请求，但独立编辑弹窗一直留在“找不到会话”页面。原因是 active 校验中的目录回退和空 workspace 可以在会话记录消失后继续匹配。现在会话作用域要求同步记录存在，沿用既有关闭、abort 和 URL 清理；草稿不要求会话存在。
- 旧桌面候选和修复前 production web 的真实 Server 回归均复现；修复后的新 win-unpacked 候选观察值分别为卡片 0、编辑器 0、旧 URL 不可读、删除过程中上游编辑请求 0。production web 完整 live 用例 3/3、route fixture 24/24，串行零重试；App 和 E2E typecheck 通过。一次中间验证未显式指定静态目录，沿共享 server 路径读到了非候选 dist，仍失败；保留日志，修复验证显式指定候选 dist。
- 仅证实正常退出后重开的小图路径及在线删除已打开结果的场景；不是全量权限撤销／断线删除、正在生成时强杀、长期资源、普通会话 streaming 性能或辅助技术验收。**不放行发布。** 详见[原始证据清单](evidence/image-reopen-delete-20261129/hashes.json)。

## 2026-11-29：上游已接单后的删除与暂时不可写（追加）

保留 HTTP 等待者，确认本地供应商读完 PNG 后删除原会话，再放行响应。修复前虽未写入消息，提交仍返回 200 和内存中的图片；修复后返回 400 image-edit-scope，无图片、无改投、无重复派发。收据写回匹配原 id、作用域及指纹，响应复用收据可见性检查。真实 Server + production Web 4/4；Server handler／三种强杀测试 5/5。

独立 win-unpacked 与新编译 sidecar 在隔离 profile 实测：先暂存撤回，已生成但不追加，清除撤回后只向原会话追加一次；再于另一请求已接单时删除，会话卡片、编辑器为零，原请求返回 400。只读 DB 对原／对照会话检查：仅对照会话存在，消息、输入和编辑收据均零。功能断言通过，但候选退出码 2147483651，驱动超时；留存的隔离服务按路径、命令行、哈希和 PID 单独清理。不是正常退出通过，也不等价于账户授权撤销。本轮不改现用 App；**不放行发布**。见[本轮摘要](evidence/image-inflight-20261129/summary.json)与[校验清单](evidence/image-inflight-20261129/hashes.json)。

## 2026-11-29：桌面退出竞态定位（追加，仅诊断）

同一隔离候选四个全新 profile：无图片直接退出复现 0x80000003 和完成端口句柄错误；完整图片场景直接退出也有 exit 0 样本。两类场景分别等待已有 killSidecar IPC 完成后退出均为 0、无服务残留。直接退出时 Electron 发出 quit 仍有 ProcessWrap／额外 PipeWrap；before-quit、will-quit 都未等待异步 service stop。旧驱动非零退出先抛错、跳过残留清理，180 秒超时不代表主进程仍存活。无原生栈，不能指定失效句柄的最终所有者。未修改生产代码；正常退出验收与发布仍未放行。见[退出证据](evidence/desktop-exit-20261129/summary.json)。

## 2026-11-29：桌面正常退出修复（追加）

首次 before-quit 同步阻止退出，等待已发起的启动、重启或停止操作以及服务清理结束，再恢复一次退出。不在 will-quit 启动子进程。停止 CLI 命令本身设 30 秒超时，失败记日志；不把超时当成服务已停。重新构建未安装的 Windows production-channel 桌面候选，保持上轮 CLI 不变。空闲直接退出、完整图片竞态后直接退出、连续两次退出和关闭最后窗口，四个新隔离 profile 均只完成一次 service stop，先于 will-quit；退出码均为 0、无残留、驱动自然结束。没有由驱动提前停服务。定向单测 28/28，桌面类型检查通过。复现范围内正常退出已通过，不外推到系统注销、更新安装或其他平台，完整发布仍不放行。见[本轮证据](evidence/desktop-exit-fix-20261129/summary.json)。

## 2026-11-29：断线期间删除原会话（未通过）

三个独立 production Web profile 均复现：删除发生在浏览器与隔离 Server 的连接被切断后；事件连接恢复，旧编辑器 12 秒内未关闭。带对照的样本先验证未删除时重连可继续编辑，再断线删除，重连后页面三次查询原会话均为 404，独立收据读取返回 400 image-edit-scope；同一文档内仍有 1 张结果卡和 1 个编辑器，旧 blob URL 仍可读 209 字节。仅首次图片派发，对照会话未变。这是客户端缓存清理失败，不是服务端重新交付；不等价于账号授权撤销。本轮仅新增验收回归，未改生产代码。发布继续阻塞。[日志、截图及观测](evidence/image-disconnect-20261129/summary.json)。

## 2026-11-29：Web 重连后原会话删除（修复复验通过）

原失败样本保留。会话查询返回匹配 ID 的 SessionNotFoundError 时，现在与在线删除共用缓存清理；历史页失败、断网、其他 ID 和被新事件取代的旧查询不能据此清理。同一文档内结果卡和编辑器消失，原 Blob URL 的 fetch 被拒绝；对照会话未改，供应商仅收到最初一次请求。未删除会话的重连可继续编辑。生产构建定向 1/1、完整图片 live 5/5（串行零重试），相关单测 113/113，App 和 E2E 类型检查通过。输入框就绪中位数 1505 → 1531 ms（每侧 10 样本），不用于普通流式或长期内存签收。仅关闭此 Web 删除边界，账号/工作区撤权未验，不发布。[摘要与原始证据](evidence/image-disconnect-fix-20261129/summary.json)。


### 会话保留时撤销成员访问权：前置核查（2026-11-29）

本地 V2 会话与图片服务使用服务级认证，现有隔离 fixture 未接入可独立撤销的成员身份。未执行动态撤权验收，不以删除、密码轮换或模拟拒绝代替，整体发布仍阻塞。[核查依据与恢复验收条件](evidence/image-access-review-20261129/review.md)。


### 范围纠正：Koda 本机单用户客户端（2026-11-29）

产品范围已确认为本机单用户。此前将“失去访问权”推演成“同一会话内撤销成员 A、保留成员 B”是验收范围误判；该项不适用，不记通过，不再作为发布阻塞。无需引入成员身份或 ACL。仍按原会话、目录和工作区归属校验结果，不改投、不重复派发；暂时不可写与会话删除分开处理。此更正不改变其他验收项的状态。


### Web 成功响应丢失后刷新（2026-11-29）

服务端提交后丢弃 HTTP 200 响应，刷新后通过同一 edit ID 的 GET 收据确认原消息。浏览器提交、供应商接单和原会话新增结果各一次；对照会话和输入行未变。定向 1/1、完整图片 Web 回归 6/6，零重试，E2E 类型通过。仅关闭这一边界，不代表桌面重启或整体放行。[证据](evidence/image-response-reload-20261129/summary.json)。


### 本机单用户图片编辑复验（2026-11-29）

修复大图取消笔画后遮罩像素漂移。新生产 Web 模拟回归 24/24、真实 Server 回归 6/6；Windows 隔离桌面实际退出、同 profile 重开再编辑通过。多人撤权不适用；这不是整体发布放行。参见[结果、失败首轮及范围](evidence/image-single-user-20261129/acceptance.md)。


### Windows 桌面丢响应与异常终止（2026-11-29）

同一候选丢失成功响应后正常退出、重开并通过原收据核对，验证通过。强制终止后原结果仍在，但客户端恢复请求 ID 可丢失；另一次探针发现重开后的正常退出仍可能报无效句柄。桌面异常恢复未通过，不整体放行。[分轮证据](evidence/image-desktop-receipt-20261129/acceptance.md)。


### Windows 主进程强制终止后的只读核对（2026-11-29）

桌面改为在编辑 POST 前提交原作用域和请求 ID。新隔离候选丢响应并强制终止后，从原卡只读查到原消息，无额外派发；读、写本机恢复记录失败的反向测试通过。历史无效句柄未定因，不因本轮退出码为 0 而关闭。未整体放行。[逐轮证据与边界](evidence/image-native-receipts-20261129/acceptance.md)。
