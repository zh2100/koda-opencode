# Chromium 解码图片缓存最小复现

这是手动、诊断用途的静态页面，不是 OpenCode 产品验收或性能基准。`index.html` 没有框架、网络资源、计时器、持久存储或应用依赖；可单独复制并通过本地 HTTP 服务打开。不需要 App 构建、生产 Server、数据库、凭证或图片供应商。

## 手动操作

从 `packages/app` 执行：

```cmd
bun run e2e/performance/image-edit/decode-cache/server.ts
```

打开输出的 loopback 地址（默认 `http://127.0.0.1:48183`），选择复用模式，点击 `Prepare synthetic PNG`，反复点击 `Show four images` 和 `Remove images`。最后点击 `Release retained resources`。输出显示 PNG SHA256、大小、循环数、URL 创建／撤销数和 DOM 图片数。每次重新载入可重新选择模式。

- `unique`：每轮新建四个 Blob URL 和图片元素，移除后撤销四个 URL。
- `stable`：复用四个 URL，每轮新建图片元素，最后统一撤销 URL。
- `elements`：URL 和四个图片元素均复用，最后释放元素引用和 URL。

该页面生成相同的 2048×2048 合成 PNG，不接收用户文件。页面限制 CSP，服务仅监听 `127.0.0.1`，只提供 `/`。不要连接现用浏览器的调试端口，不要打开真实会话或配置。

## 可选自动化诊断

使用仓库已安装的 Playwright Chromium，从 `packages/app` 执行（Windows cmd）：

```cmd
set DECODE_CACHE_PORT=48183&& set DECODE_CACHE_CYCLES=120&& bun x playwright test --config e2e/performance/image-edit/decode-cache/playwright.config.ts --output ../../.tmp/decode-cache-new-run
```

输出路径应每次唯一，保留全部失败与慢轮；不要覆盖旧运行。循环数允许 30–200，默认 120。单个模式可加 `--grep "unique"` 等。显式配置串行、零重试、不复用已有服务；仅启动自己的静态服务，测后由 Playwright 关闭。它不加载普通项目 Playwright 配置，不启动 App 或 V2 Server。`*.manual.ts` 不进入默认 `*.spec.ts` 手动性能发现规则。

可选 `DECODE_CACHE_BROWSER` 控制隔离浏览器启动（不安装／下载浏览器，不连接现用 profile）：

| 值                        | 启动选择                                                                                 |
| ------------------------- | ---------------------------------------------------------------------------------------- |
| `bundled-default`（默认） | Playwright 默认 headless shell                                                           |
| `bundled-d3d11`           | 同一 headless shell，`--use-angle=d3d11`                                                 |
| `bundled-full-d3d11`      | Playwright `chromium` channel，完整 Chromium 的新 headless，D3D11                        |
| `chrome-d3d11`            | 已安装 Chrome 的隔离 headless，D3D11                                                     |
| `chrome-software`         | 已安装 Chrome，`--disable-gpu --use-angle=swiftshader`，**不承诺禁用 GPU rasterization** |
| `chrome-cpu`              | 上述 Chrome 参数再加 `--disable-gpu-rasterization`                                       |

例如在命令前设置 `set DECODE_CACHE_BROWSER=bundled-d3d11&&`。是否成功使用目标后端，以每个 JSONL scope 的 `browserVersion`、`browserCommand`、`systemInfo.gpu.auxAttributes` 和 `featureStatus` 为准；参数本身不是证据。本机默认 147 headless shell 为软件合成／软件光栅，D3D11 可启用 NVIDIA；158 Chrome 的两种软件参数组合实际状态不完全相同。每个测试独立 context，Playwright 可在同一 worker 内复用 browser；失败会导致 worker／browser 重建，必须记录，不能一概声称所有模式共用同一 browser。

自动化逐轮确认解码和精确计数，使用 compositor screenshot 确保发生绘制，但不保存每轮 screenshot body；采集 memory-infra 原始 trace、GC 后 heap／DOM、浏览器进程信息，以及 Windows 工作集／私有内存。检查点为初始、第 1／10／30／60／最终轮、释放引用、清 HTTP 缓存、critical 压力通知、reload。无 sleep 或机器依赖内存／时间阈值；通过只代表操作和采样完成。

采集器复用相邻 `../receipt-native-memory.ts`，需要仓库 Playwright 依赖；只有 HTML 是零应用依赖的可携带复现。自动化也依赖 Bun 启动静态服务；Playwright worker 实际运行时以原始 JSONL 的 `runtime` 为准，不能从 `bun x` 推断 worker 使用 Bun。可用 `bun run typecheck:e2e:image-edit` 检查相关 TypeScript。

## 解读与限制

- HTTP cache 清理不承诺清理解码缓存；压力通知返回也不承诺全部消费者已完成回收。
- Chromium `at_raster` 不是“仍显示／应用仍引用”的证据，`locked_size=0` 不等于所有引用计数均为 0。
- GPU 路径还可能报告 `gpu/image_*` 和 `discardable/image_*`；GPU 图片没有 `locked_size` 字段时必须记为缺失，而不是 0。147 GPU 源码的 detailed dump 按 `GetTotalSize()` 报告上传图片，且有未关联 GPU 端资源 ID 的 TODO，不能将该项直接称为实际驻留显存或与 CPU 缓存作物理内存等价比较。
- 完整浏览器可能有无 Document 的备用 renderer；分析应唯一匹配有活跃 Document 的 workload renderer，同时保留其他进程，不能取第一个 renderer。OS 查询可遇到已退出子进程，JSONL 记录 `memoryMissingIDs`；缺失 workload renderer 的指标不能算通过。
- allocator 父子项、ownership 关联的 discardable/shared memory 可能重叠，不得相加或与 Windows 工作集作等式对账。
- trace 可能将同一 PID／时间戳／ID 的 allocator 分片；应按无冲突 key 合并、ownership 边去重，不能只取一个分片。
- 循环有限、图片内容相同，trace／截图／GC／自动化有干扰；不证明长期有界、无泄漏或产品内存验收通过。元素复用模式主动保留元素，不是生产隐藏 DOM 或跨会话缓存方案。
- 2026-11-28 的 120 轮证据在验收记录及 `.tmp/image-minimal-20261128/`。未向 Chromium／第三方提交 issue，也未授权提交。不同运行的条目数与分配大小可以不同，不应将单次观察写成通用阈值。
- 同日版本／后端矩阵及失败证据在 `.tmp/image-backend-20261128/`。后端和版本／包类型／Skia 配置有混杂，单次有限窗口不能支持“升级浏览器已修复”或“启用／关闭 GPU 可解决产品问题”。
