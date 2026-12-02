# 聊天项目文件链接修复验收记录

日期：2026-12-03

基线：`fa21f1f7bffc99df1468e7448edb091a3dc871dc`（`dev`）

## 问题与修复

聊天正文中的 `[打开作品](鹈鹕骑自行车3D.html)` 此前由浏览器相对 `oc://renderer/` 解析，丢失了项目目录。对于项目 `D:\测试`，应打开的是 `D:\测试\鹈鹕骑自行车3D.html`，而不是 renderer 下的同名页面。

本次沿用现有桌面文件打开接口，不改全局协议、导航策略或 Electron IPC：

1. Markdown 根节点监听点击，读取 anchor 的原始 `getAttribute("href")`，而非已解析的 `.href`。
2. 通过会话 DataProvider 回调交给 App，以当前绑定的项目目录解析路径，并使用当前页面固定的 Server SDK 判断连接归属。
3. 本地桌面且格式允许时调用 `platform.openLocalFile(fileURL)`，消费该点击，避免 renderer 导航。
4. Web、远程连接、WSL 或缺少文件打开接口时，对可识别的项目链接消费点击并显示现有国际化错误提示。
5. HTTPS、localhost HTTP、页内锚点保持原行为。Markdown 净化器和 worker 加载逻辑均未更改，没有放宽 `file:` 等协议的 HTML 净化策略。

## 范围与边界

- 路径解析覆盖 Windows/POSIX、中文、URL 编码、项目目录中的空格及字面 `#`/`%`、根目录、尾分隔符和 Windows 大小写。
- 规范化后的路径必须位于项目路径前缀内；拒绝越界路径、UNC、其他盘符、NTFS 流、编码分隔符/NUL、非法编码、控制字符以及 Windows 保留名等。
- 仅允许指定文档/媒体扩展名；不从聊天链接启动可执行文件、脚本或快捷方式。
- `ServerConnection.local` 的实际实现已验证：base sidecar 和普通 loopback HTTP 被视为本地，WSL/SSH（即便代理地址为 loopback）及远程 HTTP 不被视为本地。
- 项目范围校验是 URL/路径级的词法校验，**不是**文件系统 `realpath` 或符号链接隔离保证。本次未增加任意文件读取能力，也未改已有桌面 opener 的权限边界。
- 没有读取用户安装态配置、凭据或会话，没有重启/替换当前 App 或 Server，没有调用真实模型供应商。

## 自动化结果

统一使用隔离 HOME/XDG/APPDATA、离线配置和 Bun **1.3.14**。

| 检查                                                                 | 结果                                 |
| -------------------------------------------------------------------- | ------------------------------------ |
| 新增路径及浏览器 DOM 点击测试，2 文件                                | **57 pass / 0 fail，104 assertions** |
| 既有 Markdown 流、worker 协议/队列/transport、代码状态等回归，6 文件 | **38 pass / 0 fail，89 assertions**  |
| App `bun typecheck`                                                  | 通过                                 |
| session-ui `bun typecheck`                                           | 通过                                 |
| App `bun typecheck:e2e`，包含新增 spec                               | 通过                                 |
| 生产构建                                                             | 基线、候选及隔离桌面接口构建均通过   |
| `git diff --check`                                                   | 通过                                 |

定向测试命令（从仓库根调用本工作区的隔离 runner；实际工作目录是对应 package）：

```text
node .tmp\project-links-test.mjs app test --tsconfig-override ./tsconfig.test.json --conditions=browser --preload ./happydom.ts ./src/utils/project-file-link.test.ts ./test-browser/markdown-file-link.test.ts
node .tmp\project-links-test.mjs session-ui test ./src/components/markdown-stream.test.ts ./src/components/markdown-worker-protocol.test.ts ./src/components/markdown-worker-queue.test.ts ./src/components/markdown-inline-code-kind.test.ts ./src/components/markdown-code-state.test.ts ./src/components/markdown-worker-transport.test.ts
node .tmp\project-links-test.mjs app typecheck
node .tmp\project-links-test.mjs session-ui typecheck
node .tmp\project-links-test.mjs app typecheck:e2e
```

Bun 的测试 tsconfig 目录句柄警告和 KaTeX quirks-mode 提示为非致命；上述测试均 exit 0。Vite 有 chunk 大小、已有混合静态/动态导入等警告，未作为无警告构建声称。

## 完整页面回归

新增 `packages/app/e2e/regression/project-file-link.spec.ts` 使用确定性 mock 服务数据，在真实会话正文中渲染中文 Markdown 链接；生产页面包含实际 Markdown 解析、净化及 DataProvider 调用链。

- 基线隔离桌面接口模式：**2 个用例失败**，LTR/RTL 均未调用文件打开接口，符合原问题。
- 最终候选隔离桌面接口模式：**2 pass**，LTR/RTL 均恰好传入 `file:///D:/测试/鹈鹕骑自行车3D.html` 对应的标准编码 URL，无会话页跳转或新弹窗。
- 候选 Web 模式：**2 pass**，LTR/RTL 均显示“加载文件失败”，不跳到 renderer-relative 页面。
- 外部 HTTPS 链接保留原始目标。

桌面模式使用 `.tmp/project-links-desktop.vite.ts` 仅在测试构建中注入 Platform，并通过 Playwright 拦截记录 `openLocalFile` 的 URL；没有修改生产入口。执行：

```text
node .tmp\project-links-e2e.mjs baseline
node .tmp\project-links-e2e.mjs candidate
node .tmp\project-links-e2e.mjs web
```

**验收到 Platform 接口为止，不是实际 Electron/操作系统打开验收。** 现有 renderer → preload → IPC → `shell.openPath` 转发链已源码核查，但本次未启动系统浏览器、未打开用户真实作品，也未用新构建替换正在运行的应用。

`.tmp` runner/config/log 为本工作区临时验收产物，不属于提交内容；默认 Web 回归 spec 可由包内现有 Playwright 配置运行。

## 生产性能对比

使用既有 `prompt-directory-benchmark.spec.ts`，24 轮历史，每次命令重复 2 次，每个重复含 3 个独立页面试验。基线由 Vite pre-load 插件读取上述 HEAD 的已修改文件，未覆盖工作区源码。独立随机 loopback 端口，串行运行基线/候选，不接触当前 App/Server。

指标：会话和 composer 就绪时间，单位 ms。以下列出全部试验与各组三次的中位数，避免只报告较好结果。

| 对比 | 版本/重复 | 3 次试验                    | 中位数  |
| ---- | --------- | --------------------------- | ------- |
| 首轮 | 基线 1    | 2963.59 / 2057.63 / 2104.17 | 2104.17 |
| 首轮 | 基线 2    | 2163.39 / 2066.68 / 1931.94 | 2066.68 |
| 首轮 | 候选 1    | 3360.73 / 2500.44 / 3113.45 | 3113.45 |
| 首轮 | 候选 2    | 3093.89 / 2219.94 / 2046.77 | 2219.94 |
| 复测 | 基线 1    | 2941.62 / 2919.90 / 2771.30 | 2919.90 |
| 复测 | 基线 2    | 2840.80 / 2535.58 / 2302.50 | 2535.58 |
| 复测 | 候选 1    | 2792.63 / 2470.10 / 2093.30 | 2470.10 |
| 复测 | 候选 2    | 2312.65 / 2310.61 / 2513.74 | 2312.65 |

所有 benchmark 用例均通过。首轮候选偏慢，复测候选则低于对应基线，基线本身也有明显波动；当前样本**未显示稳定可重复的回退，但不足以证明零性能影响或宣称性能提升**。路径解析仅在点击时执行，没有为每次 Markdown 渲染解析所有链接。

```text
node .tmp\project-links-performance.mjs baseline
node .tmp\project-links-performance.mjs candidate
```

原始记录：`.tmp/project-links-performance-{baseline,candidate}{-first,}.log`、`.tmp/project-links-tests.log`、`.tmp/project-links-markdown-regression.log`、`.tmp/project-links-e2e-{baseline,candidate,web}.log`。

## 交付状态

源码、测试及本记录留在工作区，尚未提交、推送、打包或发布。当前已安装的应用不会因这些源码改动自动获得修复；仍需后续获授权的构建/发布及桌面人工打开验收。
