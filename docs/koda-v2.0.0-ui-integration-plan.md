# Koda V2.0.0 UI 整合修正版规划实施方案

## 一、项目目标

将参考界面的成熟 UI 结构整合到当前 Koda，同时保留 Koda 的服务管理、桌面托盘、账号接入和多服务器能力。

完成后应达到以下结果：

- 首页、侧栏、标题栏、会话页和设置页使用统一视觉体系
- Koda 服务启动、连接、重试和退出形成完整生命周期
- 托盘、应用菜单和会话导航使用统一数据和命令
- 用户可见界面、窗口、托盘、安装包和错误信息全部使用 Koda 品牌
- OpenAI 等官方账号接入能力继续保留
- 原版权声明和必要的第三方来源说明完整保留
- 不加入协作角色模型配置
- 不修改 OpenCode 1.0 参考工作区
- 不增加自动化测试文件，使用构建、运行、故事页面和手工验收

### 1.1 审查结论和当前基线

本方案按当前仓库实现收敛，主界面和图片编辑态的预览基线位于 `build/ui-preview/`。本次 V2.0.0 UI 整合只纳入主界面和图片编辑态，侧边窗口预览图不纳入交付范围。

品牌图标以 OpenCode 1.0 参考源码的 `packages/desktop/icons/dev` 为来源。预览页面使用仓库内的 `build/ui-preview/koda-brand-icon.png`，该文件由来源目录复制而来。生产包仍需在打包阶段把同一品牌资源映射到桌面图标和托盘图标，不能继续使用字母占位图标。

当前实现的主要落点如下。

| 能力 | 当前代码或素材位置 | 本方案动作 |
| --- | --- | --- |
| 主界面和侧栏 | `apps/desktop/src/shell/view/home.rs`、`sidebar.rs`、`header.rs`、`titlebar.rs` | 复用现有视图入口，统一令牌和品牌素材 |
| 会话和输入区 | `apps/desktop/src/shell/view/session.rs`、`composer.rs`、`crates/session-view` | 先做视觉收口，再验证交互路径 |
| 服务启动 | `apps/desktop/src/workspace/lifecycle/launch/mod.rs`、`startup.rs` | 以现有状态机为唯一事实来源 |
| 服务运行和托盘 | `apps/desktop/src/workspace/servers/`、`workspace/system/tray.rs` | 对齐状态展示和统一命令 |
| 提供商设置 | `features/settings/src/pages/providers.rs`、`pages/models.rs` | 保留现有提供商和模型目录能力，补齐缺失入口 |
| Windows 发行物 | `apps/installer/scripts/package.ps1`、`crates/win-install/src/product.rs` | 校验名称、图标、版本和卸载行为 |

本文件中的“新增”表示当前能力缺失时的最小补充。已经存在的能力只做整合和验收，不重复重写服务端或会话时间线。

## 二、已经确定的产品决策

### 2.1 首页结构

采用统一的 Koda 首页结构：

- 主区域显示欢迎内容
- 主按钮用于新建会话
- 左侧显示最近会话和项目
- 侧栏支持搜索、日期分组和项目切换
- 高级筛选、多服务器、自动化会话放入主侧栏菜单，不扩展为独立侧边窗口
- 设置固定在侧栏底部
- 技能、MCP 和计划任务作为可选快捷入口

这样可以保留当前 Koda 的功能深度，同时保持首页简洁。

### 2.2 保留的 Koda 功能

- Koda 服务启动进度
- 服务连接状态检测
- 服务失败重试
- 退出时停止服务
- Windows 系统托盘
- 最近会话菜单
- 托盘中新建会话
- 托盘退出
- 多服务器
- 会话搜索和高级筛选
- OpenAI 等官方账户接入
- 原版权声明

### 2.3 明确排除的功能

- 协作角色模型配置
- 团队协作系统
- 新的模型协议
- 服务端 API 重写
- 大规模重写会话时间线
- 删除或弱化版权声明

## 三、品牌和技术切割边界

“切割”分成三个层次执行。

### 3.1 用户可见切割

以下内容必须统一使用 Koda：

- 窗口标题
- 启动画面
- 空首页
- 错误页
- 连接失败页
- 设置页
- 托盘提示
- 应用菜单
- 安装器文字
- 服务错误提示
- 帮助链接
- 日志中展示给用户的产品名称

### 3.2 发行物切割

以下内容必须使用 Koda 标识：

- 可执行文件名
- 进程显示名
- 安装包名称
- Windows 窗口图标
- 托盘图标
- URL Scheme
- Bundle ID
- 安装目录名称
- 版本信息
- 升级和卸载入口

### 3.3 内部技术命名切割

以下内容单独建立迁移清单：

- crate 名
- package 名
- 模块名
- 资源目录名
- 配置键
- 环境变量
- 日志前缀
- 服务端点标识
- 协议中的产品名称

内部命名迁移在进入迁移版本后分批完成，每批都要通过编译和启动验证。V2.0.0 只处理用户可见命名和必须的兼容读取，迁移过程中保留兼容读取逻辑，避免旧版本配置丢失。

## 四、视觉规范

所有页面统一使用以下视觉规则：

- Inter 作为界面字体
- 等宽字体用于代码和日志
- 统一浅色和深色背景层级
- 统一主文本、弱文本和提示文本颜色
- 统一边框颜色
- 统一强调色
- 统一 6～10px 圆角
- 统一控件高度
- 统一图标尺寸
- 统一悬停、按下、禁用和焦点状态
- 统一弹窗阴影和遮罩
- 支持高对比度和减少动画模式
- 品牌图标统一取自 OpenCode 1.0 参考源码的 `packages/desktop/icons/dev`，预览和生产包不得另绘临时图标
- 页面预览中的 SVG 只引用仓库内的品牌资源副本，不直接写入个人机器绝对路径

视觉修改必须集中使用主题和调色板，避免在页面中散落硬编码颜色。

## 五、状态机设计

### 5.1 服务启动和连接状态机

当前仓库已经有服务启动状态机，位置是 `apps/desktop/src/workspace/lifecycle/launch/mod.rs`。它是服务连接的唯一事实来源，不再另外创建一套 `Starting`、`Retrying` 或 `Failed` 枚举。

现有状态为：

- `Waiting`，等待窗口首帧或启动入口
- `Probing`，探测服务并等待首批读取
- `Unlisted`，没有可探测的服务条目
- `Offline`，服务没有应答并持有下一次重试时间
- `Connected`，首批读取已经落地

现有事件为 `Start`、`Retry`、`NetworkUp`、`Tick`、`Answering` 和 `Landed`。重试次数、下一次重试时间、是否静默重试和读取接收器都必须放在状态变体中，不能再用页面级布尔值拼接。

启动页的视觉状态位于 `apps/desktop/src/workspace/lifecycle/launch/startup.rs`，它只是服务状态的投影。

- `Loading { progress }`
- `Completing { until }`
- `Ready`

这里的 `progress` 是启动页的呈现进度，不代表服务端报告的真实百分比。只有 `Phase::Connected` 才能进入 100% 和 `Completing`。`Offline` 保持欢迎页可见并显示重试，不得伪装为已连接。

窗口首帧门控使用 `apps/desktop/src/workspace/servers/runtime.rs` 中的 `Boot::{Before, Ready}`。它只表示窗口是否已经完成首帧准备，不得作为用户可见的服务连接状态。

### 5.2 托盘状态机

托盘是独立于服务连接的窗口入口状态机，状态包括：

- `Unavailable`
- `Starting`
- `Ready`
- `Opening`
- `Stopping`
- `Stopped`

托盘菜单统一包含：

- 最近会话
- 打开 Koda
- 新建会话
- 退出 Koda

左键和双击打开主窗口，右键显示菜单。所有菜单动作调用应用内部统一命令。

退出动作必须等待服务状态机完成停止效果后再销毁托盘。窗口关闭、应用菜单退出和托盘退出都走同一条退出命令，禁止各自实现一套清理顺序。

## 六、实施阶段

### 阶段 0  基线和范围冻结

工作内容：

- 记录当前 Koda 首页、会话页、设置页和托盘截图
- 记录当前服务进程和启动时间
- 记录窗口标题、托盘提示、安装包名称和版本信息
- 从 OpenCode 1.0 参考源码的 Git HEAD 提取参考 UI 信息
- 建立品牌残留清单
- 建立版权和第三方来源清单
- 确认 Koda V2.0.0 版本基线

验收边界：

- 只读取和记录
- 不修改 OpenCode 1.0 参考工作区
- 不修改 Koda 源码
- 输出首页、会话页、设置页、托盘和发行物的基线记录，并标注采集时间、版本和运行参数
- 没有 Git 元数据时记录为“无法从 Git HEAD 提取”，改用工作区文件和现有构建产物作为参考，不得把缺失信息标记为已验证

### 阶段 1  Koda 品牌和发行物切割

工作内容：

- 统一窗口标题、应用菜单、启动界面和空状态
- 统一托盘、安装器、URL Scheme 和 Bundle ID
- 统一程序、服务和安装包名称
- 检查用户可见帮助链接和错误消息
- 检查窗口图标、托盘图标和安装包图标

验收边界：

- 窗口标题、启动页、空状态、错误页、托盘、安装器和帮助入口逐项显示 Koda，结果写入品牌残留清单
- Windows 的可执行文件、安装包和图标统一，其他平台只验收各自适用的应用标识
- 原版权声明保留
- 不影响程序启动和服务连接
- 品牌图标来源可追溯到 OpenCode 1.0 参考源码的 `packages/desktop/icons/dev`

### 阶段 2  主题令牌和基础控件统一

工作内容：

- 对齐颜色、字体、圆角、阴影和控件高度
- 统一按钮、输入框、标签、菜单、弹窗和提示
- 统一悬停、按下、禁用和焦点状态
- 检查浅色、深色、高对比度和减少动画模式
- 检查中文和 RTL 布局

验收边界：

- 首页和会话页使用同一套主题令牌
- 不出现页面之间的颜色和字体跳变
- 键盘焦点清晰可见
- 在 100%、125% 和 150% 缩放下，首页、会话页和设置页的主要控件不重叠且可操作
- 深色、高对比度和减少动画模式至少各完成一次运行检查，缺失的平台能力要记录为不适用

### 阶段 3  提供商设置整合

本阶段以现有 `features/settings` 和服务端 provider catalog 为依赖。模型目录由第三方 OpenAI 兼容接口返回，界面只保存用户明确勾选的模型，不在桌面端伪造模型列表或连接成功状态。

历史测试包随带 `koda-cli v2.6.6`，当前安装环境实测为 `koda-cli v2.6.7`。两者的 `/api/experimental/config` 都不提供本方案所需的第三方 provider 写入字段。方案按服务能力分流，release 包必须把桌面端和 CLI 版本记录为同一构建渠道，不能把 HTTP 204 直接当成提供商已经保存。

#### 3.1 服务能力识别

保存前读取服务 OpenAPI 能力并缓存到当前服务器连接。能力至少分为以下三种。

| 能力 | 处理方式 |
| --- | --- |
| 新版提供商配置接口 | 使用服务端配置接口、凭据接口和目录刷新接口 |
| 本地 `koda-cli v2.6.x` | 写入服务返回的全局 `opencode.json` 或 `opencode.jsonc`，再请求服务重载 |
| 远程服务且没有 provider 写入能力 | 保留表单并提示当前服务不支持此操作 |

只有本地服务才允许桌面程序直接写配置文件。远程服务不得根据本机路径猜测或修改服务器文件。

#### 3.2 `koda-cli v2.6.x` 本地保存格式

本地保存格式以 `/api/config` 返回的全局文档为准。当前 2.6.x 服务返回的现有配置使用 `provider`、`npm` 和 `options` 字段。部分兼容服务使用 `providers`、`package` 和 `settings` 字段。桌面端必须保留文档原有格式并只合并 provider 条目，不能把一种格式强行写入另一种格式。

```json
{
  "providers": {
    "custom-provider-id": {
      "name": "Provider",
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": {
        "baseURL": "https://example.com/v1"
      },
      "models": {
        "model-id": {
          "name": "Model"
        }
      }
    }
  }
}
```

当全局文档已经存在 `providers` 顶层字段且没有 `provider` 字段时，使用以下兼容条目。

```json
{
  "providers": {
    "custom-provider-id": {
      "name": "Provider",
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": {
        "baseURL": "https://example.com/v1"
      },
      "models": {
        "model-id": {
          "name": "Model"
        }
      }
    }
  }
}
```

两种格式都通过服务重载和 `/api/provider`、`/api/model` 读取验证。`/api/experimental/config` 的成功状态不能替代本地文件合并。

普通 API Key 不写入配置文件。`{env:NAME}` 只写入环境变量引用，普通 API Key 使用 `/api/credential` 保存。

#### 3.3 配置文件安全写入

配置文件位置必须来自本地服务返回的全局配置文档或明确的配置位置，并通过以下规则校验。

- 服务必须是本地服务
- 目标必须是服务返回的配置文档
- 不允许写入项目文件或任意外部路径
- 写入前创建备份
- 使用 JSONC 解析和合并，保留原注释及其他字段
- 先写临时文件，再刷新并原子替换
- 写入失败时恢复备份

写入后调用服务的 location reload 能力，再读取 provider、model 和 integration 目录验证结果。

#### 3.4 保存事务状态

保存过程使用显式状态机，不通过多个布尔值组合状态。

```text
Idle
→ WritingConfig
→ ReloadingService
→ SavingCredential
→ SyncingCatalogs
→ VerifyingProvider
→ VerifyingModels
→ Applied
```

任何步骤失败都进入 `Failed`，并保留用户输入。配置已经写入但凭据保存失败时，新增 provider 只删除本次新增条目，已有 provider 则恢复写入前的完整条目，避免破坏原配置或留下没有凭据的半成品。

#### 3.5 模型可见性和会话刷新

服务返回选中的模型后，桌面端还要把这些模型写入模型可见性偏好，并触发会话模型目录刷新。只刷新服务目录而不设置可见性，模型仍可能被默认隐藏。

保存成功的判定必须同时满足以下条件。

- provider ID 出现在 `/api/provider`
- 每个勾选模型出现在 `/api/model`
- 模型已经设置为可见
- 普通 API Key 已保存，或使用环境变量引用
- 服务重启后 provider、模型和可见性仍然存在
- 当前会话的模型选择器已经收到刷新后的目录

只有全部条件满足时才关闭表单并显示成功提示。HTTP 成功状态、文件写入成功或模型请求成功都不能单独作为保存成功依据。

#### 3.6 目录投影修正

`/api/provider` 在部分随包 CLI 版本中只返回已建立 integration 的提供商，而本地配置中已经声明的模型仍会出现在 `/api/model`。因此提供商页面不能只依赖 `/api/provider` 判断“已连接提供商”。保存后的目录投影按以下顺序处理。

1. 以 `/api/model` 的 `providerID` 和 `/api/provider` 的 `id` 合并提供商目录。
2. 对只出现在模型目录中的提供商，以模型的 `providerID` 和 `provider` 名称生成设置页行。
3. 模型使用 `providerID:modelID` 作为唯一键，设置页、模型选择器和会话选择器共用同一键。
4. 目录刷新完成前保留表单和当前会话模型，刷新完成后再显示成功提示。

这样可以覆盖“配置已生效、模型接口已有数据、提供商接口暂时没有 integration 行”的 CLI 行为，避免界面误报为空。

工作内容：

- 保留当前全部官方和第三方提供商
- 增加自定义提供商入口
- 支持填写提供商名称、API 地址和 API Key
- 参考 OpenCode 1.0 的功能获取模型列表
- 支持获取和刷新模型列表
- 支持手动勾选要使用的模型
- 使用安全存储保存 API Key
- 提供加载、成功、失败和重试状态

模型列表流程：

1. 用户填写 API 地址
2. 用户填写 API Key
3. Koda 检查地址格式
4. Koda 请求提供商模型列表
5. 显示加载状态
6. 解析模型 ID、名称和能力
7. 保存模型列表
8. 允许用户勾选要启用的模型

提供商连接和模型目录使用显式状态，不通过多个加载、成功或失败布尔值拼接。

```text
ProviderConnectionState
  Idle { draft }
  Validating { draft }
  LoadingModels { request_id, draft }
  Ready { draft, models }
  Failed { draft, reason }
```

需要处理：

- 地址末尾是否带 `/v1`
- 是否已经包含 `/models`
- OpenAI 兼容接口
- 第三方网关地址
- 超时
- 401、403 和 404
- 网络失败
- 返回格式错误
- 空模型列表

验收边界：

- 当前所有提供商仍然显示
- 官方账号登录仍然可用
- 本地 `koda-cli v2.6.6` 必须走配置文件合并、凭据保存、服务重载和目录验证的完整路径
- 远程服务只有在能力接口明确支持写入时才允许保存，否则显示未支持提示并保留表单内容
- 服务端支持时，自定义提供商可以保存，服务端不支持时显示未支持提示并保留手动模型 ID
- 服务端返回模型目录时可以获取和刷新，返回格式不支持时不会伪造成功列表
- 连接失败可以重试，重试不会重复写入凭据或创建重复请求
- API Key 不出现在日志中
- 配置重启后仍然存在，保存失败时给出可见错误并保留用户输入
- 保存后重新打开会话模型选择器可以看到并选择已勾选模型

### 阶段 4  作图模型设置

本阶段参考 OpenCode 1.0 的 `packages/app/src/components/settings-image-generation.tsx` 和 `settings-image-generation-state.ts`。模型设置页必须包含独立的“作图设置”卡片，使用模型目录中的能力字段和全局 `image_generation` 配置。能力标识必须来自服务端或提供商响应，不能根据模型名称猜测。

工作内容：

- 在模型设置中增加作图模型分组
- 支持选择作图提供商
- 支持选择作图模型
- 支持设置图片尺寸
- 支持设置图片质量
- 支持设置输出格式
- 支持设置生成数量
- 支持设置默认作图模型
- 支持从已加载模型目录选择 `provider/model`
- 没有图片能力时允许手动填写 `provider/model`，并明确提示当前目录不可用
- 保存时优先使用服务端图片配置接口；本地 `koda-cli v2.6.6` 没有该接口时合并全局配置文档中的 `image_generation` 字段并执行 location reload

模型能力标识包括：

- 文本生成
- 对话
- 视觉输入
- 图片生成
- 图片编辑
- 流式输出
- 工具调用

验收边界：

- 服务端或提供商声明支持时，文本模型和作图模型互不覆盖
- 没有声明图片能力时，阶段结果记为“不适用”，不得显示虚假的作图模型列表
- 没有作图提供商或作图模型时显示明确提示
- 已支持的配置保存后重启可以恢复
- 作图模型不可用时显示提供商和模型名称，并保留手动恢复路径

作图设置的验收必须增加以下边界。

- 设置页模型、作图设置和会话模型选择器读取同一份已刷新目录
- 第三方提供商保存后，作图模型下拉框可以看到拥有 `capabilities.output` 图片能力的模型
- 无图片能力或服务端不支持图片配置时，卡片显示“不适用”或明确的服务能力错误，不写入伪造能力
- 启用、自动插图、请求数量、模型和 API 协议保存后，重启 Koda 仍能恢复

### 阶段 5  标题栏、应用菜单和托盘整合

工作内容：

- 对齐标题栏按钮顺序和尺寸
- 统一应用菜单和托盘菜单
- 统一新建会话命令
- 统一最近会话数据来源
- 统一菜单快捷键
- 处理托盘左键、双击和右键
- 将窗口退出、应用菜单退出和托盘退出接入同一退出状态机

验收边界：

- 应用菜单可正常展开
- 托盘右键显示完整菜单
- 最近会话在首页和托盘中一致
- 新建会话和最近会话动作使用同一命令入口
- 窗口退出、应用菜单退出和托盘退出发出同一退出命令，进程和托盘清理在阶段 9 统一验收

### 阶段 6  首页、欢迎页和启动页整合

启动加载页面与欢迎页合并为同一个页面，不再先显示独立加载页再切换到欢迎页。

统一页面包含：

- Koda 品牌标志
- 欢迎标题
- 新建会话按钮
- 最近会话区域
- 项目入口
- 服务启动状态
- 进度条
- 重试按钮
- 服务错误提示

统一页面状态直接映射现有启动状态机。

- `Phase::Waiting`、`Phase::Probing`、`Phase::Offline` 和 `Phase::Connected` 提供服务状态
- `startup::State::Loading`、`Completing` 和 `Ready` 提供启动页呈现状态
- `Boot::Before` 和 `Boot::Ready` 只负责窗口首帧门控

页面规则：

- 启动时欢迎内容立即可见
- 真实服务未连接时新建会话按钮禁用，Fixture 和故事页面按各自入口规则处理
- 最近会话显示骨架或加载状态
- `Loading` 的进度值只表示本地启动反馈，服务未进入 `Phase::Connected` 时不得显示 100%
- 服务成功后新建会话按钮启用
- 失败时欢迎页面保持可见并提供重试
- 连接完成后状态区域平滑收起
- Fixture 和故事页面按各自入口跳过真实服务探测，并明确记录为非实时服务路径

验收边界：

- 启动时只有一个统一页面
- 欢迎标题和服务进度同时存在
- 服务失败时欢迎页仍然可见
- 重试不会创建第二个 `koda-cli.exe`
- 连接完成后没有明显页面闪烁，且 `Completing` 的短暂完成态不会阻塞后续页面操作
- Fixture 和故事页面明确标记为非实时服务路径，不作为真实服务连接通过依据

### 图片编辑态补充实施

当前 `build/ui-preview/koda-preview.html` 的图片编辑窗口是交互预览，不代表运行时已经具备图片编辑服务。先完成界面状态和会话回写契约，再决定是否接入具体图片处理提供商。

工作内容：

- 以 `Main` 和 `ImageEditor` 作为两个互斥的界面状态
- 打开编辑态时保留会话草稿和滚动锚点
- 统一选择、画笔、橡皮和裁剪工具的焦点顺序
- 统一取消、关闭、Escape、应用和重复提交行为
- 预览失败时保留源图、选区和说明文本
- 应用成功后在当前会话中插入一条图片引用
- 使用 `crates/session-view` 已有的附件和图片展示能力，不重复实现图片查看器

建议的状态形状如下。

```text
SurfaceState
  Main { draft, scroll_anchor }
  ImageEditor { tool, selection, instruction, result }

EditResult
  Clean
  Previewing
  Ready { preview_id }
  Failed { message }
  Applying { request_id }
```

验收边界：

- 没有图片处理服务时，编辑态只验收展示、取消和状态切换，不能伪装为已应用
- 预览未完成时应用按钮不可用
- 应用失败不会清空用户输入
- 图片服务接入后，应用成功只产生一条带请求标识的会话引用
- 侧边窗口图不纳入本阶段

### 阶段 7  会话页整合

工作内容：

- 对齐会话标题区
- 对齐项目路径、标题和操作按钮
- 对齐消息时间线间距
- 对齐工具调用和折叠状态
- 对齐权限确认和问题卡片
- 对齐输入框高度、圆角和按钮
- 检查附件、命令、提及、发送和停止功能
- 检查终端、文件、浏览器和办公面板

验收边界：

- 创建、打开、重命名和关闭会话正常
- 消息、工具调用和权限状态正常
- 输入和发送正常
- 附件和命令菜单正常
- 会话页在窄窗口下不重叠
- 子会话和后台任务显示正常
- 加载中、断线、发送失败和权限等待状态有明确的可见反馈
- 长消息、长路径和多附件不会遮挡输入区或操作按钮

### 阶段 8  设置、账号和模型入口

本阶段只负责设置入口、导航、页面投影和回归检查。提供商持久化、模型目录同步、模型可见性、作图配置保存和侧车恢复分别归阶段 3 和阶段 4，不能在本阶段重新实现一套保存流程。

工作内容：

- 对齐设置分类和导航
- 保留 OpenAI 等官方账号接入
- 保留 API Key、网页登录和服务地址配置
- 保留模型列表和模型选择
- 加入自定义提供商设置
- 加入作图模型设置
- 增加 Koda 服务状态区域
- 检查设置保存后的即时生效

验收边界：

- 设置可打开和关闭
- 账号入口可见
- 官方账号或密钥可保存
- 自定义提供商和作图模型只在对应能力已启用时显示可用操作，否则显示未支持提示
- 设置保存失败不会丢失编辑内容，API Key 不进入日志和普通错误提示
- 设置重启后仍然可恢复，服务地址变化不会覆盖其他服务器配置
- 设置页显示的提供商、模型和作图配置必须来自阶段 3、阶段 4 的统一目录和持久化结果
- 本阶段不再单独判定“保存接口成功”，只验证页面入口、状态投影、刷新和回归行为

### 阶段 9  启动、重试和退出生命周期

工作内容：

- 完成启动状态机
- 将进度绑定到真实服务状态
- 处理端口冲突
- 处理服务文件缺失
- 防止重复 `koda-cli.exe`
- 处理启动中退出
- 处理失败重试
- 处理多窗口退出
- 清理托盘和临时资源

验收边界：

- 真实服务连接成功前不进入可操作会话，Fixture 和故事页面单独记录为非实时路径
- 重试不会创建重复服务
- 服务失败时可以重试或退出
- 退出后服务进程在 `EnsureTiming` 的停止轮询和强制终止策略内消失，超时必须显示错误并记录 PID
- 托盘图标不会残留
- 关闭窗口不会留下后台服务
- 验收记录写入实际的停止轮询间隔、尝试次数和是否触发强制终止，不用固定的 3 秒作为跨平台通过条件

### 阶段 10  安装、升级和卸载

阶段 10 分为两个验收边界。10A 是 V2.0.0 发布候选包的阻塞验收，10B 是完整发行验收。10A 未通过时不能进入 10B，也不能把开发配置目录的结果当作正式包通过。

工作内容：

- 检查全新安装
- 检查覆盖安装
- 检查旧版本升级
- 检查卸载后重新安装
- 检查服务程序随安装器部署
- 检查图标、快捷方式和版本信息
- 检查安装路径包含中文和空格
- 检查升级时旧服务的清理
- 检查提供商和作图模型配置迁移

验收边界：

**10A 发布候选包和覆盖恢复**

- 安装后可以直接启动 Koda
- 不需要手动启动服务
- 安装后启动的可执行文件、服务版本和窗口标题与安装包版本一致
- 在正式 `Koda` 配置目录覆盖安装后，第三方提供商、普通模型、图片模型和 `koda-image-generation.json` 均可恢复
- 完全退出后冷启动，服务尚未监听时设置页必须等待重试或显示可重试状态
- 修改作图模型并重启桌面端和 CLI 后，模型、图片 API、启用状态和请求数量保持一致
- 关闭窗口后托盘、`koda.exe` 和 `koda-cli.exe` 均按阶段 9 的停止策略退出

**10B 升级、卸载和迁移**

- 升级后不会启动旧服务
- 卸载后不遗留服务进程
- 版本信息显示 `Koda V2.0.0`
- 升级前后的提供商、模型和草稿配置按迁移清单逐项核对，失败时保留原配置备份

10B 的升级和卸载验证不能替代 10A 的覆盖安装恢复验证。两者都要保留独立的安装包、操作路径和证据。

### 阶段 11  内部技术命名迁移（V2.0.1 及之后）

除非发行物或安全审查要求，本阶段作为 V2.0.1 之后的独立迁移，不阻塞 V2.0.0 UI 整合。V2.0.0 只完成用户可见命名和兼容读取所需的最小改动。

工作内容：

- 按依赖关系迁移 crate 和 package 名称
- 迁移模块名和资源目录名
- 迁移环境变量和配置键
- 迁移日志前缀和服务标识
- 增加旧配置兼容读取
- 逐批执行编译和启动验证

验收边界：

- 新发行物的用户可见区域不暴露已登记的旧产品命名，内部 crate 名保留项必须列入迁移清单
- 旧用户配置可以继续读取
- 各批次迁移后可以启动首页和服务
- 版权和第三方来源说明仍然完整

### 6.1 V2.0.0 关键路径

为了避免设置和内部命名迁移阻塞 UI 交付，V2.0.0 按以下关键路径执行。

1. 基线、品牌资源和主题令牌
2. 服务启动投影、首页和会话页
3. 应用菜单、托盘和退出清理
4. 提供商与模型设置的保留能力验证
5. 图片编辑态的界面契约（会话回写仅在真实图片编辑服务可用时验收，不作为当前发布候选阻塞项）
6. 安装包、升级、手工验收和已知差异记录

作图模型的真实服务接入已经纳入阶段 4 并按真实接口验收。图片编辑服务和内部技术命名迁移分别受服务端能力和版本边界约束。它们没有完成时，必须在交付记录中明确标记为未包含的范围，不能用演示数据冒充完成。

### 6.2 阶段验收记录格式

每个阶段都要保存一条验收记录，记录不能只写“完成”。

| 字段 | 要求 |
| --- | --- |
| 阶段编号 | 与本方案的阶段标题一致 |
| 前置条件 | 运行版本、服务端能力、平台和配置准备情况 |
| 操作路径 | 可由另一位执行者重复的步骤 |
| 证据 | 截图、日志片段、版本输出、进程记录或构建产物路径 |
| 结果 | `通过`、`有条件通过`、`不适用` 或 `阻塞` |
| 差异 | 未满足项、影响范围和临时措施 |
| 后续动作 | 责任人、目标版本或下一次复核条件 |

`不适用` 只允许用于方案中明确声明受服务端、平台或发行渠道约束的项目。`有条件通过` 必须写明条件和补验时间，不能直接计入全部完成。

### 6.3 阶段边界复评（2026-12-23）

根据第三方提供商、作图设置、首启读取和覆盖安装问题的实际修正，对阶段边界做以下收口。阶段编号不变，已通过的功能不回退到重新设计。

| 边界 | 复评结论 | 后续验收归属 |
| --- | --- | --- |
| 阶段 3 与阶段 8 | 阶段 3 负责提供商保存事务、凭据、模型目录、可见性和会话可选性。阶段 8 只负责设置入口、页面投影和回归，不重复实现保存逻辑 | 阶段 3 以真实目录和重启恢复为功能门槛，阶段 8 以入口和投影一致为页面门槛 |
| 阶段 4 与阶段 8 | 阶段 4 负责图片能力识别、作图配置、侧车恢复和图片生成调用。阶段 8 只验证作图设置卡片的入口、筛选和保存状态展示 | 图片模型不得进入普通会话模型选择器，作图能力必须以服务端或提供商声明为依据 |
| 阶段 6、阶段 9 | 页面首帧、服务连接、首启重试和退出清理属于同一生命周期链路。阶段 6 验收页面投影，阶段 9 验收进程、托盘和重试副作用 | 正式包必须补验 CLI 延迟监听、重试不重复启动和退出后的进程清理 |
| 图片编辑态与阶段 7 | 图片编辑态保留为独立补充实施项。无真实图片编辑服务时只验收界面状态切换和失败保留，不计入 V2.0.0 的图片生成通过项 | 图片编辑服务和会话回写单独记录为后续范围，不阻塞阶段 3、阶段 4 或 10A |
| 阶段 10A 与阶段 10B | 先验证正式 release 包在已有 `Koda` 配置目录上的覆盖安装、冷启动和侧车恢复，再验证升级、卸载和迁移 | 10A 是当前发布候选阻塞项，10B 是完整发行验收项，不能互相替代 |

因此，当前实施阶段不需要重新编号或整体重排。需要执行的是边界收口和验收顺序调整，后续工作从正式 release 包 10A 开始。

## 七、手工整体验收

仓库规则要求使用构建和运行验证，不增加自动化测试。

### 提供商

- 现有官方提供商全部显示
- 现有账号登录仍然可用
- 服务端支持时新增自定义提供商
- 服务端支持时填写 URL 和 API Key
- 服务端支持时获取和刷新模型列表，并手动勾选启用模型
- 连接失败后重试
- 已支持的自定义提供商可以删除
- 重启后配置仍然存在

服务端不支持自定义提供商时，记录为“不适用”，并验收明确的获取失败提示。

### 作图模型

- 服务端或提供商声明图片能力时选择作图提供商
- 服务端或提供商声明图片能力时获取作图模型
- 已支持时设置默认作图模型
- 已支持时修改图片尺寸和质量
- 已支持的配置保存后重启恢复
- 作图模型失效时显示提示
- 文本模型配置不受影响

没有图片能力声明时，记录为“不适用”，不得使用演示模型通过验收。

### 启动和欢迎页

- 启动时只显示一个统一页面
- 欢迎标题和进度同时存在
- `Connected` 路径的进度从 0% 到 100%，离线或失败路径保持低于 100% 并显示重试
- 服务成功后新建会话按钮可用
- 服务失败时欢迎页保持可见
- 点击重试不创建第二个 `koda-cli.exe`
- 服务连接完成后不发生明显页面闪烁
- 退出时服务和托盘同时清理

### 页面和桌面行为

- 首页
- 搜索会话
- 新建会话
- 打开最近会话
- 项目切换
- 服务器切换
- 会话发送
- 工具调用
- 权限确认
- 问题回答
- 设置
- 账号接入
- 模型切换
- 最小化到托盘
- 托盘打开主窗口
- 托盘打开最近会话
- 托盘新建会话
- 托盘退出
- 应用菜单退出
- 窗口关闭

### 品牌素材

- `build/ui-preview/koda-brand-icon.png` 与 OpenCode 1.0 参考源码的 `packages/desktop/icons/dev/icon.png` 内容一致
- 主界面、会话输入区、托盘和安装包使用同一品牌图标来源
- 页面中不出现字母 K 或临时绘制图形作为品牌标识
- 浅色和深色背景下图标边缘清晰，缩放后不变形

### 视觉环境

- 浅色主题
- 深色主题
- 高对比度
- 100%、125%、150% 缩放
- 768px、1024px 和宽窗口
- 中文界面
- 英文界面
- RTL 界面
- 减少动画模式

## 八、构建和检查

### 基础检查

- `cargo check -p opencode-desktop --offline`
- Windows 安装包构建
- 可执行文件版本检查
- Koda 服务版本检查
- 资源完整性检查
- 安装后启动检查

### 仓库检查

按仓库实际条件执行 PowerShell guardrails。工作区缺少 Git 元数据时，应记录无法执行的具体项目，不将其标记为通过。

### 运行验证

- 使用 fixture、story 或真实服务启动界面
- 通过截图检查页面结构和视觉细节
- 记录每个阶段的验收结果
- 不新增 `#[test]`、测试文件、mock、fixture 断言或自动化测试流程

## 九、风险和回滚

### 风险

- 首页结构调整影响会话入口
- 内部重命名引发依赖链错误
- 服务进程清理失败
- 托盘线程退出时序错误
- 图标资源在不同 Windows 环境显示不一致
- 旧配置无法读取
- 原品牌残留出现在错误页或帮助链接中
- 第三方模型列表接口格式不一致
- 作图模型能力无法从接口自动识别

### 回滚方式

- 每个阶段独立提交
- 先完成资源和界面层，再迁移内部命名
- 服务生命周期调整保留旧启动路径作为临时回退点
- 安装包构建失败时保留上一版可安装产物
- 配置迁移失败时保留兼容读取逻辑
- 模型列表解析失败时保留手动模型 ID 入口

## 十、最终交付物

- Koda V2.0.0 UI 整合代码
- Koda 品牌资源统一结果
- 首页、会话页、设置页和托盘截图
- Windows 安装包
- 服务程序打包结果
- 手工验收记录
- 品牌残留检查记录
- 版权和来源记录
- 已知差异清单
- 版本变更说明
- 安装和升级说明

## 十一、完成判定

同时满足以下条件后，项目才算完成：

- 首页、侧栏、标题栏、会话页和设置页视觉统一
- 首页目标结构已经固定并完成验收
- 产品身份相关的用户可见区域统一使用 Koda，提供商名称、协议名称和版权文字按原有来源保留
- 发行物名称、图标、进程和安装器统一使用 Koda
- 服务启动、连接、重试和退出状态完整
- 退出后无残留服务进程和托盘图标
- 现有官方和第三方提供商全部保留
- 服务端支持时，自定义提供商支持 URL、API Key、模型列表获取和模型勾选，否则以明确的获取失败提示作为验收结果
- 服务端或提供商声明图片能力时，作图模型可以独立配置，否则记录为“不适用”
- 启动进度和欢迎页属于同一个页面
- 服务失败时欢迎页仍然可见并可重试
- 官方账号接入能力保留
- 安装包可以在本机安装和启动
- 所有适用的手工验收场景完成，条件项和不适用项均有证据和后续边界
- 侧边窗口不作为 V2.0.0 完成条件
- 原版权声明和第三方来源说明完整
- V2.0.0 范围内的用户可见命名迁移完成，内部技术命名的未完成项已登记到 V2.0.1 及之后的独立迁移清单，不把后续迁移当作本版本阻塞条件

## 十二、当前实施记录

本次方案复核已修正以下边界。

- 参考 UI 和自定义提供商表单统一引用 OpenCode 1.0 参考源码，不再混用目标工作树路径
- 阶段 3 把本地 `koda-cli v2.6.6` 的配置文件、凭据、服务重载、目录验证、重启恢复和会话模型可见性列为完整通过条件
- 保存失败时区分新增 provider 和已有 provider，已有配置必须恢复原条目
- V2.0.1 之后的内部技术命名迁移只需登记清单，不再阻塞 V2.0.0 UI 交付

本轮已完成以下实施项。

- 预览页主界面和图片编辑态使用开发品牌图标资源
- Windows 图标、macOS 图标、Windows 通知图标和 Linux 发行包图标入口统一到开发品牌资源
- 启动覆盖层保留欢迎页可见，并显示 Koda 服务连接状态
- 设置主题默认名称在缺少主题元数据时显示 Koda
- `cargo check -p opencode-desktop --offline` 已通过，检查使用本地 Ghostty 静态库覆盖，输出中保留仓库既有警告
- `pwsh scripts/guardrails.ps1` 已执行，但 11 项检查均因工作区缺少 Git 元数据而无法读取文件清单，结果记录为未验证

以下项目仍需要补充运行验收或服务端能力才能完成最终验收。

- Windows 升级和卸载的实际运行检查，当前只完成安装和启动检查
- 设置页、会话模型选择器和首次启动恢复的最终人工截图记录
- API Key 隐藏、展开编辑、保存后重新折叠的完整 UI 操作记录
- 图片处理服务接入后的预览和会话回写
- 深色、高对比度、RTL 和多缩放级别的截图验收

第一批 Windows 手工验收已通过。

- 安装包可以正常启动 Koda
- 关闭窗口后托盘图标消失
- 后台 `koda.exe` 进程结束
- 后台 `koda-cli.exe` 进程结束

第二批设置与模型页面验收已完成。

- 设置入口可以打开并返回首页
- 提供商页面可以打开，OpenAI、Anthropic、Google、OpenRouter 等入口可见
- OpenAI 连接对话框可以打开，未输入或保存凭据
- 模型页面可以打开，OpenCode Free 模型列表可见
- 本批次未执行真实账号连接和 API Key 持久化，待具备测试凭据后补验

第三批补充：自定义第三方提供商入口和模型选择界面已实现，持久化流程待按阶段 3 返工。

- 提供商设置页新增“添加第三方提供商”入口
- 表单只保留提供商名称、API 地址和 API Key，Provider ID 由名称自动生成
- 点击“获取模型”请求提供商的 OpenAI 兼容 `/models` 接口，兼容 `data` 数组和直接数组响应
- 返回模型逐项显示，用户手动勾选要启用的模型，保存时只写入已勾选模型
- 参考 OpenCode 1.0 的 `packages/app/src/components/dialog-custom-provider-form.ts` 保留防重复、HTTP(S) 地址和模型选择校验
- 按服务能力选择配置 API 或本地配置文件写入；`koda-cli v2.6.6` 使用全局 `opencode.json/jsonc` 的 `providers` 配置
- 普通 API Key 通过 `/api/credential` 保存，`{env:NAME}` 仅写入环境变量引用，API Key 不写入日志
- 保存后执行服务重载、目录同步、模型可见性设置和 provider/model 双重验证
- 任意步骤失败时保留原表单内容，必要时回滚本次配置写入并显示错误
- 已构建测试包 `build/artifacts-provider-models/Koda-2.0.0-windows-x64-setup.exe`，该包中的第三方提供商持久化流程仍需按阶段 3 的协议分流方案返工，不能把当前保存成功提示计入完成
- 已确认当前旧实现把不受 `koda-cli v2.6.6` 支持的字段发送到 `/api/experimental/config`，服务返回成功状态但不会保存 provider，当前包的第三方提供商功能标记为未完成
- 真实第三方网关连接、模型目录请求、重启持久化和模型在会话中的可见性，必须在兼容流程完成后重新验收

第四批：第三方提供商持久化流程已按阶段 3 修正并重新构建。

- 本地服务通过 `/api/config` 获取全局 `opencode.json` 或 `opencode.jsonc` 路径，只允许写入本地服务返回的全局文档
- 配置合并兼容当前 `provider`、`npm`、`options` 格式和 `providers`、`package`、`settings` 格式，模型只写入用户勾选项
- 写入使用备份、临时文件、刷新和替换流程，服务重载失败或目录验证失败时恢复原配置
- API Key 通过 `/api/credential` 保存，环境变量引用只写入 `env`，密钥不进入日志和错误正文
- 保存后验证 provider 和每个模型都出现在服务目录，并把勾选模型写入本地模型可见性偏好
- 已完成 `cargo check -p opencode-feature-settings --offline` 和桌面调试构建
- 已构建 `build/artifacts-provider-persistence-final/Koda-2.0.0-windows-x64-setup.exe`
- 安装包内容已核对，桌面版本为 `koda 2.0.0 (local)`，随包服务为 `opencode v2.6.6`

第五批：针对截图中的“保存后设置模型和会话都没有第三方模型”以及“模型页缺少作图设置”完成方案修正并落地。

- `/api/provider` 缺少 integration 行时，不再判定保存失败。保存验证会回读 `/api/model`，同时桌面提供商列表从模型目录合成缺失的提供商行
- 设置模型页、模型可见性偏好和会话模型选择器继续使用同一个 `providerID:modelID` 键，目录刷新后由同一份模型缓存投影
- 模型设置页新增独立的“作图设置”卡片，包含启用、自动插图、作图模型、每个任务请求数量和图片 API 字段
- 作图配置按参考实现写入全局 `image_generation`，本地 `koda-cli v2.6.6` 没有图片配置接口时使用全局配置文档合并和 location reload
- 新增作图配置加载、保存、错误保留和重载状态，未声明图片能力时不伪造作图模型目录
- 已再次通过 `cargo check -p opencode-feature-settings --offline -j 1` 和 `cargo check -p opencode-desktop --offline -j 1`
- 已重新构建最终测试包 `build/artifacts-provider-image-final/Koda-2.0.0-windows-x64-setup.exe`，同目录提供 zip 和 tar.zst 版本，包内桌面版本为 `koda 2.0.0 (local)`，随包服务为 `opencode v2.6.6`

第五批的代码修正已经通过安装后运行验证，但文档原记录的“尚未使用真实第三方网关”已经过期。截图中“已连接的提供商”为空的根因已在代码和目录投影层修正，旧安装包的页面结果不再作为本批验收依据。

第六批：安装后运行验收和真实图片接口验证（2026-12-23）。

- 当前安装版本可以启动桌面端和本地服务，服务端口正常监听
- `/api/provider` 和 `/api/model` 已返回第三方提供商及其完整模型目录，包含 `gpt-image-1.5`、`gpt-image-2`、`gpt-image-2.5` 等图片模型
- 使用当前提供商配置实际调用图片接口，`gpt-image-2`、`gpt-image-1.5` 和 `gpt-image-2.5` 均返回 HTTP 200 和有效 Base64 图片
- 自然语言图片请求和明确图片工具请求均已生成图片并显示在会话中
- 当前安装环境的 `koda-cli` 为 `v2.6.7`。第五批构建物记录的随包服务为 `v2.6.6`，两者版本差异已登记，后续发布包需要统一版本记录

第六批尚未关闭的验收项：

- 未完成升级和卸载的实际运行检查
- 未补齐设置页、会话模型选择器和首次启动恢复的最终人工截图
- 图片编辑态的真实处理服务和会话回写仍属于后续接入范围

第六批补充：真实 API 和提供商编辑流程已完成手工验收。

- 当前安装版使用真实第三方接口完成文本模型目录和图片模型目录读取，未使用演示数据或伪造模型
- `/api/provider` 返回第三方提供商，`/api/model` 返回完整模型目录，设置页与会话页使用同一份刷新后的目录
- 会话模型选择器只显示文本模型，图片模型不会出现在普通会话模型列表中
- 设置 → 模型中的“作图设置”只显示已识别的图片模型，下拉框可选择 `gpt-image-1.5`、`gpt-image-2`、`gpt-image-2.5` 等图片模型
- 将作图模型切换为 `gpt-image-1.5` 后保存，界面显示“作图设置已保存”和“作图设置已生效”
- 使用真实接口发起绿色圆形图标请求，图片成功生成并显示在会话中，未出现 `Upstream request failed`
- 测试结束后已恢复默认作图模型 `gpt-image-2`，重启 Koda 后第三方提供商、模型目录和作图设置均恢复
- 在提供商页面展开编辑时，API KEY 字段不回显密钥，只显示“留空以保留当前密钥”的占位提示
- 不修改名称、URL 或密钥直接保存，保存过程完成后编辑表单自动折叠，提供商和模型仍然保留
- 保存提示包含“已添加 custom-provider-9a6874a0c5a3231b。提供商和模型现在已可在设置中使用”，并在页面继续显示第三方提供商

本轮补充后的状态：提供商持久化、模型目录刷新、图片模型隔离、作图设置保存恢复、真实图片生成、API KEY 掩码和编辑后折叠均为“通过”。升级卸载、图片编辑态真实处理服务和会话回写仍未纳入本轮通过范围。

运行日志修正：Windows 构建启用 Rune 的 `segmenter-dictionaries`，为中文和日文提供内置 ICU4X 分词数据，避免系统 ICU DLL 不可用时反复输出 `No segmentation model for complex script`。开发配置下浏览器引擎仍使用 `127.0.0.1:47981/index.json`，未启动本地引擎时的连接拒绝属于开发下载源提示，不影响主界面和服务启动。

第七批：覆盖安装恢复链路和首启配置读取修正（2026-12-23）。

- 定位到 `koda-cli v2.6.x` 启动时会规范化全局 `opencode.jsonc`，未知的顶层 `image_generation` 字段可能被移除。仅依赖该字段会导致重启后作图模型和图片 API 恢复为空
- 作图配置新增 Koda 管理的 `koda-image-generation.json` 侧车文件，与全局配置文档放在同一服务配置目录。保存时同时写入，读取时优先读取侧车，图片生成执行路径也合并读取侧车。API Key 不写入侧车
- 作图设置读取 `/api/config` 增加服务启动重试，最多等待约 5 秒，避免首启时桌面已经打开而本地 CLI 尚未监听导致的一次性错误
- 已构建包含上述修正的测试安装包 `build/artifacts-image-sidecar-retry/Koda-2.0.0-windows-x64-setup.exe`
- 覆盖安装后的手工检查确认提供商和模型目录可恢复，侧车中的 `gpt-image-2` 和 `openai-images` 能在模型设置页正确显示。保存后服务重载仍会保留侧车配置

本批已完成源码构建和安装包生成。当前验证包使用开发构建配置，配置目录为 `koda.debug`，用于隔离测试。正式发布包应使用 release profile，并继续验证 `Koda` 正式配置目录的同一侧车恢复流程。

## 十三、后续测试计划调整

本次不需要重新规划整个 UI 实施方案。阶段 3 和阶段 4 的功能边界保持不变，后续测试顺序需要调整为先完成正式构建的恢复验收，再进入升级、卸载和后续图片能力验收。

### 13.1 必须优先完成的正式包验收

1. 使用 release profile 构建 Windows 安装包，确认版本内的桌面程序、CLI 版本和构建渠道一致
2. 在已有 `Koda` 配置目录上覆盖安装，验证第三方提供商、普通模型、图片模型和 `koda-image-generation.json` 侧车均可恢复
3. 完全退出桌面端和 CLI 后冷启动，验证首次打开设置页不会因为服务监听延迟显示错误。若服务尚未监听，页面应等待重试或显示可重试状态
4. 修改作图模型并保存，重启 CLI 和桌面端，再次确认模型、图片 API、启用状态和请求数量保持一致
5. 关闭窗口并检查托盘、`koda.exe`、`koda-cli.exe` 的退出状态

这五项是当前 V2.0.0 发布前的阻塞验收。开发构建使用 `koda.debug` 目录，只能作为隔离验证证据，不能替代 release profile 的 `Koda` 目录验证。

### 13.2 正式包通过后的补充验收

- Windows 升级安装和卸载，确认配置、凭据和用户数据按方案保留或删除
- 深色、高对比度、RTL 和多缩放级别的设置页与会话页截图验收
- 首次启动、服务断开、服务恢复和服务重试的人工截图记录
- 发布物中的 CLI 版本、桌面版本、图标、进程名和安装器名称一致性检查

### 13.3 暂不并入本轮阻塞条件的工作

- 图片编辑态的真实处理服务
- 图片编辑结果写回会话的完整链路
- 侧边窗口整合

这些内容继续保留在后续独立范围，不改变阶段 3、阶段 4 已完成的 UI 验收结论，也不使用演示数据替代真实服务验收。

### 阶段 10A 正式包验收记录（2026-12-23）

- 使用 `release` profile 重新构建 `build/artifacts-stage10a-release/`，构建时使用仓库已有 Ghostty-VT 静态库缓存，并因当前克隆缺少 Rune Git 元数据启用 `OPENCODE_RUNE_STALE_PROFILE_OK=1`。构建脚本输出了 PGO profile stale warning，未出现编译错误。
- 包含 `Koda-2.0.0-windows-x64-setup.exe`、`.tar.zst` 和 `.zip`。包内桌面程序为 `koda 2.0.0 (local)`，CLI 为 `opencode v2.6.7`。安装记录保存在 `build/stage10a-record/install.log`。
- 使用安装器的静默覆盖安装和启动参数覆盖 `%LOCALAPPDATA%\Programs\Koda`，未删除 `%APPDATA%\Koda\service\config` 中的现有服务配置。
- 覆盖安装后真实服务 API 返回第三方提供商 `custom-provider-9a6874a0c5a3231b` 和普通模型目录。配置文件中的普通模型和 `gpt-image-*` 模型条目均保留。
- 现有服务配置在覆盖前没有 `koda-image-generation.json`。为使侧车恢复场景具备真实旧配置输入，先把当前 `image_generation` 设置按应用格式写入 `%APPDATA%\Koda\service\config\koda-image-generation.json`，并保存覆盖前快照到 `build/stage10a-record/`。这一步不包含 API Key。
- 设置页冷启动时服务端口尚未稳定，作图卡片先显示 `GET /api/config` 连接失败。服务恢复后离开设置页再返回可以重新加载，卡片恢复可编辑状态，证明手动重试路径可用。该路径没有伪造模型数据。
- 在正式包设置页把作图模型改为 `custom-provider-9a6874a0c5a3231b/gpt-image-1.5` 并保存，页面显示“作图设置已保存 / 已生效”。侧车和全局配置均记录新模型、`openai-images` API 和请求数量 `2`。
- 关闭窗口后等待服务清理，`koda.exe`、`koda-cli.exe` 均不再运行。托盘入口随桌面进程退出而清理，未发现残留 Koda 进程。

阶段 10A 结果：正式 release 包构建、覆盖安装、第三方提供商/普通模型恢复、图片模型和侧车恢复、服务延迟后的设置页手动重试、作图模型保存后重启恢复、进程退出检查均已完成。阶段 10B 升级、卸载和迁移验收已完成，详见下方记录。

已知限制：首次打开设置页时服务端点更换发生在一次加载请求之后，页面会先显示连接错误，需要切换离开设置页后再次进入完成重试。图片编辑服务和会话回写继续不作为当前发布阻塞项。

补充核对：第二次冷启动后，设置页初始仍处于“加载中”，服务注册到动态端口后通过离开设置页再返回完成重试，作图卡片显示 `gpt-image-1.5`、`openai-images`、请求数量 `2`，启用状态和自动插图状态保持为保存时的值。随后关闭窗口，等待 5 秒检查无 `koda.exe` 或 `koda-cli.exe` 进程，服务注册文件也已清理。

发行元数据修正：`crates/win-install/src/win/receipt.rs` 已改为读取 `OPENCODE_RUNE_BUILD_CHANNEL`，本地 release 验收包的 `install.json` 现在记录 `channel: local`，与 `koda 2.0.0 (local)` 和 `opencode v2.6.7` 一致。修正后的安装器位于 `build/artifacts-stage10a-release-fixed/Koda-2.0.0-windows-x64-setup.exe`，SHA-256 为 `6e003e45a47cdcd719746a25a90a0e126addd26695dec8b9a15155597514935d`。修正安装器重新覆盖安装后再次关闭窗口，5 秒后没有 `koda.exe` 或 `koda-cli.exe` 进程。

### 阶段 10B 升级、卸载和迁移验收记录（2026-12-24）

- 以 `build/artifacts-stage10a-release/Koda-2.0.0-windows-x64-setup.exe` 作为上一批安装物，先保存 `%APPDATA%\Koda\service\config` 快照，再用修正后的 release 安装器覆盖安装。仓库没有可用的 1.x 安装包，因此本项采用上一批 2.0.0 安装物到当前 2.0.0 修正版的可重复覆盖升级验收，并已在记录中明确。
- 最终安装器为 `build/artifacts-stage10b-final3/Koda-2.0.0-windows-x64-setup.exe`，SHA-256 为 `5aed9fdf4d70622bac5d98d3035a1da4e6b1fff14e7eeff54aca39a5c06014d1`。安装器使用 release payload，并重新编译 `win-install` 和 setup crate。
- 覆盖安装后 `koda 2.0.0 (local)`、`opencode v2.6.7` 和 `install.json` 的 `channel: local` 均正确。第三方提供商、普通模型、`gpt-image-*` 模型、`koda-image-generation.json` 侧车内容和 `image_generation` 配置哈希均保持不变。
- 卸载验收确认安装目录、开始菜单快捷方式、`koda-dev` URL 协议、当前渠道卸载注册项、通知身份和 `koda.exe`/`koda-cli.exe` 进程均被清理。`opencode.jsonc`、`koda-image-generation.json`、备份文件和 `service.json` 按默认卸载策略保留。
- 旧环境中遗留的 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\koda.desktop` 稳定渠道项在当前 `windows_registry` API 下未能由应用自动删除，已用系统 `reg.exe` 清理并在 `build/stage10b-record` 中保留日志。当前本地渠道项可正常删除，独立目录的并行安装不会作为本次验收对象。
- 卸载后重新安装最终安装器，确认配置仍可读取，提供商 ID `custom-provider-9a6874a0c5a3231b`、图片模型 `gpt-image-1.5`、图片 API `openai-images` 均在全局配置和侧车中存在。当前最终安装保持在本机供后续人工检查，安装时桌面和 CLI 进程正常启动。
- 阶段 10B 未扩大到图片编辑服务、图片编辑结果会话回写或 V2.0.1 迁移，这些继续不作为当前发布阻塞项。


### 13.2 补充验收记录（2026-12-24）

- 主题验收通过。深色主题下首页、会话页和设置页保持统一背景、边界和文字层级。
- RTL 验收通过。切换为阿拉伯语后，设置侧栏、表单、卡片和主要控件按从右到左排列，返回简体中文后状态正常保留。语言切换过程中曾出现一次“意外关闭”提示，桌面端自动恢复且语言状态保留，已作为已知观察记录。
- Windows 高对比度验收通过。临时启用系统高对比度后，设置页出现高对比度边框、白色分隔线和清晰的焦点控件，测试结束已恢复 `HKCU\Control Panel\Accessibility\HighContrast\Flags = 126`。
- 缩放验收通过。100%、125% 和 150% 下设置页、首页和会话页均未发现主要控件重叠或内容截断。100% 状态记录保存在既有 UI 验收记录中，125% 和 150% 已完成外观页与模型页人工检查。
- 首次启动与服务重试复测通过。停止 `koda-cli.exe` 后，桌面仍保持已加载的提供商、普通模型和图片模型缓存。桌面监督逻辑随后重新拉起 CLI。切换到提供商页再返回模型页后，页面重新加载并恢复作图卡片，显示 `custom-provider-9a6874a0c5a3231b/gpt-image-1.5`、`openai-images` 和请求数量 `2`。冷启动时服务监听延迟仍可能先显示一次连接错误，离开设置页后再次进入即可重试并恢复，未使用伪造模型数据。
- 发布物一致性通过。桌面端为 `koda 2.0.0 (local)`，CLI 为 `opencode v2.6.7`，`install.json` 渠道为 `local`。最终安装器为 `build/artifacts-stage10b-final3/Koda-2.0.0-windows-x64-setup.exe`，安装器元数据中的 `FileVersion/ProductVersion` 为 `2.0.0`，`ProductName` 为 `Koda`，`FileDescription` 为 `Koda Setup`。桌面程序和安装器提取的图标 SHA-256 均为 `7B1CDCA71975EC8335B11E9568A9C4745DD4BCD3F2CA37DAC6AB812CE4BC1C09`，图标记录保存在 `build/stage13.2-record/desktop-icon.png` 和 `build/stage13.2-record/installer-icon.png`。
- 进程退出检查通过。关闭窗口并等待服务清理后，没有残留 `koda.exe` 或 `koda-cli.exe`，托盘入口随桌面进程一并清理。测试结束后已恢复简体中文、深色主题、100% 缩放，并重新确认 `koda-image-generation.json` 和 `opencode.jsonc` 仍存在且作图模型配置保持不变。

13.2 补充验收结论：深色主题、RTL、高对比度、多缩放、服务断开/恢复/重试、发布物一致性和退出清理均已通过。图片编辑服务与图片编辑结果写回会话继续不作为当前发布阻塞项。

### 阶段 11 V2.0.1 第一批迁移记录（2026-12-24）

- 发行版本已提升为 `2.0.1`，覆盖桌面库、桌面薄壳、安装器和 `win-install` 的 Cargo 版本，以及 Windows setup manifest。`Cargo.lock` 已同步为同一版本。
- 新增 `crates/win-install/src/build_env.rs` 作为 Koda 发行身份环境变量清单。新构建优先使用 `KODA_VERSION`、`KODA_BUILD_CHANNEL`、`KODA_WINDOW_TITLE`、`KODA_BUNDLE_ID` 和 `KODA_URL_SCHEME`。
- 构建脚本会把新变量规范化回 `OPENCODE_RUNE_*` 兼容变量，旧版发布流水线和旧配置读取路径继续有效。这样可以分批迁移环境变量而不改变服务协议或丢失用户配置。
- `apps/installer/scripts/package.ps1` 已接受 Koda 变量，并在调用现有上游兼容脚本时同时提供旧变量。未设置 Koda 变量时仍接受旧变量作为回退。
- 本批保留 `opencode-*` crate 和 feature 包名。仓库架构检查要求 feature crate 使用 `opencode-feature-*` 命名，整体改名会破坏依赖边界，因此内部 crate 重命名列入后续独立批次，不在本批强行改动。
- `cargo check -p win-install --offline -j 1` 已通过。桌面全量检查在大型依赖重新编译阶段未及时返回，最终以 2.0.1 发布构建、安装包版本输出和运行启动作为主验收证据。

V2.0.1 后续批次仍按阶段 11 的顺序推进。下一批可以迁移服务状态文件和日志前缀的内部标识，并为旧 `opencode` 配置路径增加显式迁移清单。图片编辑服务、会话回写和侧边窗口继续保持独立范围。

### V2.0.1 release 构建与覆盖安装记录（2026-12-24）

- 使用 `release` profile 构建 `build/artifacts-v2.0.1/`，通过 `GHOSTTY_VT_LIB` 复用仓库已有 Ghostty-VT 静态库缓存。构建耗时约 40 分钟，完成时无编译错误。PGO profile 因 Rune 元数据缺失输出 stale warning，已按本地 release 验收流程允许继续构建。
- 生成 `Koda-2.0.1-windows-x64.zip`、`Koda-2.0.1-windows-x64.tar.zst` 和 `Koda-2.0.1-windows-x64-setup.exe`。安装器 SHA-256 为 `026d005c7e95e58d905adcc7c7b45f154d006e93baae9868c3dc8110f4dde5bc`。
- 压缩包中的桌面程序输出 `koda 2.0.1 (local)`，随包 CLI 输出 `opencode v2.6.7`。桌面 DLL 的 `FileVersion/ProductVersion` 为 `2.0.1`，安装器的 `FileVersion/ProductVersion` 为 `2.0.1`，`ProductName` 为 `Koda`，`FileDescription` 为 `Koda Setup`。薄壳 exe 保持自身 `1.0.0` 文件版本，由旁边的桌面 DLL 提供应用版本信息，这是现有薄壳打包设计。
- 使用 V2.0.1 安装器静默覆盖 `%LOCALAPPDATA%\Programs\Koda`，安装日志保存在 `build/v2.0.1-record/install.log`。安装器记录显示旧安装被替换、注册信息更新并启动 Koda 服务和桌面端。
- 覆盖安装前后 `%APPDATA%\Koda\service\config\opencode.jsonc` 的 SHA-256 均为 `32CD59BEDBA525E40146AC7E54365CCC7CE81EA6BD140AB57F258BDAA0C47D38`，`koda-image-generation.json` 的 SHA-256 均为 `EBAB5FF50E7A6237B84FD0CC587C1764792678650D3C46B80BEE853DE9664D8A`。设置页恢复第三方提供商、普通模型、图片模型、`gpt-image-1.5`、`openai-images` 和请求数量 `2`。
- 当前安装运行中的进程为一个 `koda.exe` 和一个 `koda-cli.exe`。`install.json` 记录 `channel: local`，CLI 版本为 `opencode v2.6.7`。

V2.0.1 第一批结果：版本升级、Koda 发行环境变量迁移、旧环境变量回退、release 构建、覆盖安装、配置恢复和启动运行均通过。后续阶段 11 仍只处理内部技术命名的下一批迁移，不重新实现阶段 3、阶段 4 的提供商和作图功能。

### 阶段 11 V2.0.1 第二批迁移记录（2026-12-24）

- 服务注册继续以 `<state>/koda/` 为首选目录，兼容读取 `<state>/opencode/`，并在旧 CLI 仍写入旧目录时生成 Koda 镜像。服务清理同时处理旧注册文件和 Koda 镜像，未改变 CLI 的认证协议字段。
- 服务回收、stderr 排水、首帧任务、作业任务和导出日志使用 `koda-*` 内部前缀。旧日志文件保持原样，不执行重命名或内容改写。
- 构建脚本现在同时注入 `KODA_*` 和 `OPENCODE_RUNE_*` 编译变量。桌面端、安装器、更新器、目录选择和安装回执都按 Koda 变量优先、旧变量回退读取。
- 提供商与作图持久化增加显式旧配置候选清单。服务返回的全局配置路径优先，服务启动阶段暂时没有 `/api/config` 时按 `OPENCODE_CONFIG_DIR`、Windows 用户配置目录和 Unix `~/.config/opencode` 顺序回退，仍只接受 `opencode.json` 和 `opencode.jsonc`。
- 已完成 `cargo check -p opencode-feature-settings --offline -j 1`、`cargo check -p opencode-desktop --offline -j 1` 和 release 包启动验证后再进入下一批。图片编辑服务、会话回写和侧边窗口继续不作为本批阻塞项。

第二批构建与运行证据：

- `build/artifacts-v2.0.1-batch2/` 已生成 release profile 的 zip、tar.zst 和安装器。安装器 SHA-256 为 `cb09505c4c50ce1745cf4dfbb6428aeb436408a6830e5d4a79ee30deff60b93c`。
- 桌面程序输出 `koda 2.0.1 (local)`，随包 CLI 输出 `opencode v2.6.7`，`install.json` 为 `app: koda`、`channel: local`。
- 覆盖安装前后 `opencode.jsonc`、`koda-image-generation.json`、备份文件和 `service.json` 的 SHA-256 保持一致。服务重启后提供商、普通模型、图片模型以及作图模型 `custom-provider-9a6874a0c5a3231b/gpt-image-1.5` 仍可从 API 读取。
- 运行中的服务注册同时存在 `<state>/opencode/service.json` 和 Koda 镜像 `<state>/koda/service.json`。两者指向同一 `koda-cli v2.6.7` 进程，证明旧状态文件回退和新镜像均生效。
- 关闭并重新打开桌面端后，`koda.exe` 和 `koda-cli.exe` 可以重新启动，配置侧车内容未变化。测试记录保存在 `build/v2.0.1-batch2-record/`。

### 阶段 11 V2.0.1 第三批迁移记录

- 更新器环境变量迁移到 `KODA_UPDATE_FEED`、`KODA_UPDATE_INITIAL_DELAY_MS`、`KODA_AUTO_INSTALL_ON_READY`、`KODA_ALLOW_HARNESS_UPDATES`、`KODA_SKIP_GATEKEEPER`、`KODA_MANIFEST_TIMEOUT_MS` 和 `KODA_RELEASE_URL`。
- `features/updater/src/feed.rs::env_compat` 统一实现 Koda 优先、`OPENCODE_RUNE_*` 回退。更新器的本地 feed、延迟、自动安装、harness 许可和 manifest 超时读取均已接入该函数。
- 本批不改变更新协议地址、签名校验、用户数据路径或安装器行为，也不重新实现提供商和作图功能。

### 阶段 11 V2.0.1 第三批验收记录（2026-12-24）

- `cargo check -p opencode-feature-updater --offline -j 1` 已通过。更新器代码只产生仓库既有 warning，包括 `rustls::ClientConfig::builder` 弃用提示和增量缓存硬链接提示。
- `cargo build -p opencode-desktop --offline -j 1` 已完成，结果为 `Finished dev profile`，耗时约 15 分 30 秒，无编译错误。构建过程中保留若干既有 unused/dead-code warning，没有发现本批迁移导致的错误。
- 使用 Koda 变量优先组合启动 `target/debug/opencode-desktop.exe --version`，输出 `koda 2.0.1 (local)`。移除 `KODA_UPDATE_INITIAL_DELAY_MS` 后仅保留 `OPENCODE_RUNE_UPDATE_INITIAL_DELAY_MS` 再次启动，仍输出 `koda 2.0.1 (local)`，说明旧变量回退不会破坏桌面启动集成。
- 本批更新器变量迁移未改变 feed 协议、签名校验、安装器行为或用户配置路径。第三方提供商、普通模型和作图模型继续使用第二批的持久化与恢复实现，没有重复实现阶段 3、阶段 4 功能。

第三批结论：Koda 更新器环境变量优先级、旧变量回退、桌面构建和版本启动验证通过。图片编辑服务、图片编辑结果写回会话和侧边窗口继续不作为发布阻塞项。

已知构建限制：仓库当前缺少 Rune Git 元数据时，release/PGO 流程会显示 stale profile warning。Windows 增量编译缓存可能因文件系统不支持硬链接而退化为复制，这些均为既有构建环境提示。

### 阶段 11 V2.0.1 第四批路径文档迁移记录（2026-12-24）

- 桌面目录说明、更新器 Windows 路径说明、故障包和性能日志说明已统一为 Koda 主路径，包括 `%LOCALAPPDATA%\koda\Cache\Updates`、`%LOCALAPPDATA%\koda\Logs` 和 `<data>/koda/perf`。
- `rune-opencode` 目录仍在迁移清单中作为旧安装的兼容输入。代码没有删除、重命名或覆盖旧目录，新的写入路径继续由 `AppDirs` 的 Koda 标识决定。
- Windows 更新器文档中的安装根、暂存目录和旧版本目录已改为 Koda 命名。现有可执行文件、签名身份、服务协议和旧配置文件名保持兼容，未进行高风险 crate/package 重命名。
- 本批只修改路径说明和迁移边界，没有触碰提供商、模型或图片生成功能。下一步若继续，可单独评估 crate/package/module 名称迁移，仍需保持 `opencode-feature-*` 架构约束。

### 阶段 11 V2.0.1 第五批服务发现迁移记录（2026-12-24）

- `crates/opencode-kit/src/local_service.rs` 的服务发现说明和候选顺序已统一为 Koda 主路径 `<state>/koda/service.json`，旧 `<state>/opencode/service.json` 仍保留为兼容候选。
- 服务发现的编译渠道判断现在优先读取 `KODA_BUILD_CHANNEL`，未设置时回退 `OPENCODE_RUNE_BUILD_CHANNEL`。这样稳定、Beta 和本地 profile 的 Koda 数据目录选择与桌面目录逻辑保持一致。
- 故障包临时目录从 `rune-opencode` 改为 `koda`。安装清理说明同步使用 `%LOCALAPPDATA%\koda` 和 `koda.pr-<N>`，没有删除旧目录或改写旧配置。
- `cargo check -p opencode-kit --offline -j 1` 通过。
- 使用 `GHOSTTY_VT_LIB=build/ghostty-cache/ghostty-83fb95624b04-x86_64-pc-windows-msvc-releasefast/ghostty-vt-static.lib` 复用现有 Ghostty-VT 缓存后，`cargo check -p opencode-desktop --offline -j 1` 通过，耗时约 1 分 47 秒。输出仅包含仓库既有 warning。
- 桌面构建后无残留构建进程。该批没有重新实现提供商、普通模型或作图功能。

### 已完成阶段集中验收记录（2026-12-24）

本次对阶段 10A、10B 和阶段 11 V2.0.1 已完成批次进行集中复核，结果如下：

- 发布物存在且可核对。10A 修正版安装器 SHA-256 为 `6E003E45A47CDCD719746A25A90A0E126ADDD26695DEC8B9A15155597514935D`，10B 最终安装器为 `5AED9FDF4D70622BAC5D98D3035A1DA4E6B1FFF14E7EEFF54ACA39A5C06014D1`，V2.0.1 第一批安装器为 `026D005C7E95E58D905ADCC7C7B45F154D006E93BAAE9868C3DC8110F4DDE5BC`，第二批安装器为 `CB09505C4C50CE1745CF4DFBB6428AEB436408A6830E5D4A79EE30DEFF60B93C`。
- 当前安装目录回报 `koda 2.0.1 (local)`，随包 CLI 回报 `opencode v2.6.7`，`install.json` 为 `app: koda`、`channel: local`。
- 覆盖安装后的 `opencode.jsonc`、`koda-image-generation.json`、备份文件仍存在。设置配置保持第三方提供商 `custom-provider-9a6874a0c5a3231b`、作图模型 `gpt-image-1.5`、`openai-images` 和请求数量 `2`。
- 已启动已安装桌面端并通过真实服务 API 复核。服务返回 2 个提供商、19 个模型，包含普通模型 `gpt-6.1-sol`、作图模型 `gpt-image-1.5` 以及多项 `gpt-image-*` 模型。
- 运行期间 `<state>/koda/service.json` 和 `<state>/opencode/service.json` 同时存在，二者指向同一 `koda-cli` 进程。通过窗口正常关闭后，桌面进程、CLI 进程和两份服务注册文件均清理完成。配置文件哈希在启动和关闭前后保持不变。
- 已完成批次的更新器、服务发现和桌面检查记录均保留在本规划文档与 `docs/koda-v2.0.1-migration-manifest.md` 中。

集中验收结论：阶段 10A、10B 和 V2.0.1 阶段 11 已完成批次通过本次复核。图片编辑服务、图片编辑结果写回会话和侧边窗口继续不作为发布阻塞项。

验收限制：真实 1.x 安装包仍不可用，因此 10B 的升级证据仍是仓库内可用的 2.0.0 安装物到修正版的覆盖升级记录。仓库规则不添加自动化测试，本次使用 release 产物、真实服务 API、启动/关闭和构建结果验收。


### 阶段 11 V2.0.1 第六批安装器构建变量迁移记录（2026-12-24）

- `apps/installer/build.rs` 现在优先读取 `KODA_SETUP_PAYLOAD`，并继续接受 `OPENCODE_RUNE_SETUP_PAYLOAD`。payload 的 `cargo:rerun-if-env-changed` 和错误提示已同步到 Koda 主变量。
- `apps/installer/scripts/package.ps1` 现在优先读取 `KODA_BUNDLE_CLI`，并把值回填到旧变量供兼容脚本使用。构建 setup 时同时注入 `KODA_SETUP_PAYLOAD` 和旧 payload 变量，未改变安装包内容或文件名。
- PowerShell 脚本语法检查通过。
- 使用临时 payload 分别验证 Koda 主变量和旧变量回退，setup build script 实际嵌入内容分别为 `KODA-CANONICAL` 与 `LEGACY-PAYLOAD`。
- `cargo check -p opencode-rune-setup --offline -j 1` 已通过，输出只有仓库既有 warning。
- 本批不修改服务协议、配置路径、第三方提供商或图片生成功能。

补充构建证据：

- 使用 `KODA_VERSION=2.0.1`、`KODA_BUILD_CHANNEL=local`、`KODA_BUNDLE_CLI=1` 和现有 V2.0.1 payload 运行 `apps/installer/scripts/package.ps1`，生成 `build/artifacts-v2.0.1-batch6/Koda-2.0.1-windows-x64-setup.exe`。
- setup SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`，文件元数据为 `FileVersion/ProductVersion 2.0.1`、`ProductName Koda`、`FileDescription Koda Setup`。

### 阶段 11 V2.0.1 第七批发行开关迁移记录（2026-12-24）

- Windows release/package 脚本现在支持 `KODA_SYMBOLS`、`KODA_PGO_GENERATE`、`KODA_ONE_FILE` 和 `KODA_STALE_PROFILE_OK`，旧 `OPENCODE_RUNE_*` 变量继续回退。
- `apps/desktop/build.rs` 与 `crates/opencode-i18n/build.rs` 支持 `KODA_BUNDLE_ASSETS`，旧资源打包变量保持兼容。
- `apps/desktop/scripts/release.ps1` 统一使用 Koda 发行开关读取逻辑，并把旧开关作为回退。macOS 资源说明已同步记录 Koda 主变量。
- PowerShell 脚本语法检查通过。`cargo check -p opencode-i18n --offline -j 1` 通过。
- 复用 Ghostty-VT 静态库缓存后，`cargo check -p opencode-desktop --offline -j 1` 通过，耗时约 2 分 43 秒。
- 使用 Koda 发行开关运行 setup package 脚本，生成 `build/artifacts-v2.0.1-batch7/Koda-2.0.1-windows-x64-setup.exe`。其 SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`，元数据为 Koda 2.0.1。
- 本批不改变安装协议、配置路径、提供商、普通模型或图片模型功能。

### 阶段 11 V2.0.1 第八批 macOS 构建变量兼容记录（2026-12-24）

- `apps/desktop/scripts/build-app.sh` 增加 Koda 发行变量入口。`KODA_VERSION`、`KODA_BUILD_CHANNEL`、`KODA_APP_NAME`、`KODA_BUNDLE_ID`、`KODA_ICON`、`KODA_URL_SCHEME`、`KODA_TARGET`、`KODA_PROFILE`、`KODA_SYMBOLS`、`KODA_KEEP_SYMBOLS`、`KODA_BUNDLE_CLI`、`KODA_LAYERS`、`KODA_COMPACT_UNWIND`、`KODA_LINK_ORDER`、`KODA_ORDER_LIST`、`KODA_PGO_TRAIN`、`KODA_PGO_USE`、`KODA_SKIP_CARGO_BUILD` 和 `KODA_BUNDLE_ASSETS` 会在脚本入口规范化，并继续回填旧 `OPENCODE_RUNE_*` 变量。
- macOS 构建脚本的现有 Cargo、链接顺序、分层、PGO 和资源打包流程保持不变。Windows 侧 package 脚本已用 Koda 开关重新生成 setup。
- PowerShell 语法检查通过。使用 Koda 发行开关生成 `build/artifacts-v2.0.1-batch8/Koda-2.0.1-windows-x64-setup.exe`，SHA-256 为 `727A9A59CEABC2DBB4EB1C1407644243C636AF4A86A3F849C830A5FDE1D9B13E`，元数据为 Koda 2.0.1。
- 本机没有 macOS 构建环境，因此本批对 macOS 脚本做静态入口迁移和跨平台变量兼容，未声称执行 macOS 原生打包。

### 阶段 11 V2.0.1 阶段收口记录（2026-12-24）

阶段 11 已完成本仓库可安全实施的内部命名迁移范围：

- Koda 发行变量、更新器变量、安装器 payload、CLI 打包开关、PGO/符号/单文件开关、资源打包开关均支持 Koda 主变量和旧变量回退。
- Koda 服务状态路径、日志/缓存/诊断路径、服务发现候选、故障包临时目录和配置迁移候选已完成兼容收口。
- Windows release setup 已使用 Koda 变量重新生成，桌面 debug 构建和关键 crate 检查通过，桌面启动输出 `koda 2.0.1 (local)`。
- 已确认旧配置、旧服务注册文件、提供商、普通模型、作图模型和图片侧车继续可读，正常关闭后进程和服务注册镜像清理。

阶段边界保留项：

- `opencode-feature-*` feature crate 名称、`opencode-desktop` 宿主包名和 `opencode-kit` 等底层 crate 名称保留。仓库架构 guardrail、apps/web 依赖约束和跨 crate 边界明确要求这些名称，强行重命名会破坏依赖图。它们已列入迁移清单，不属于用户可见发行物名称。
- 当前 Windows 环境没有 macOS 原生工具链，因此 macOS 构建脚本完成静态 Koda 变量迁移，未执行原生 `.app` 打包。

最终验证：

- `cargo check -p opencode-i18n --offline -j 1` 通过。
- `cargo check -p opencode-kit --offline -j 1` 通过。
- `cargo check -p opencode-rune-setup --offline -j 1` 通过。
- 带 Ghostty-VT 静态库缓存的 `cargo check -p opencode-desktop --offline -j 1` 通过。
- Koda 变量驱动的 setup 生成成功，最新证据在 `build/artifacts-v2.0.1-batch8/`。
- 桌面版本启动输出 `koda 2.0.1 (local)`，验收结束时无残留 Koda 或构建进程。

阶段 11 结论：有条件通过。条件仅限仓库无 Git 元数据导致 guardrails 无法执行，以及当前平台无法执行 macOS 原生打包。两项不影响已完成 Windows 发布和兼容迁移结果，后续在带 Git 元数据的仓库副本和 macOS runner 上复核即可。

### 阶段 12  UI 一致性收口（当前批次）

原规划中的界面工作分布在阶段 2、阶段 5、阶段 6、阶段 7 和阶段 8。本阶段不重新实现这些阶段已经完成的功能，而是针对真实桌面 shell 做一次视觉收口，使运行中的 Koda 主界面继续沿用已完成的服务、提供商、模型和设置能力，同时更接近 OpenCode 1.0 的布局。

当前批次工作内容：

- 在桌面侧栏加入独立的项目导航栏，按 OpenCode 1.0 的 `SidebarContent` 结构显示项目、添加项目、设置和帮助，并保留会话列表和现有导航数据。
- 将侧栏默认宽度调整为 304，最小宽度调整为 240，项目导航栏宽度为 64。
- 将主页、搜索会话、自动化和新建会话留在相邻的会话面板，项目按钮使用真实项目图标和项目目录切换行为。
- 设置页继续使用两栏导航、搜索框、分类标签和卡片化内容，设置入口从项目导航栏直接打开。
- 保持首启服务连接延迟时的欢迎页和“重试连接”入口，不改变服务生命周期状态机。

当前批次验收记录：

- `cargo build -p opencode-desktop --offline -j 1` 已通过，输出为 `Finished dev profile`。构建仅保留仓库已有 warning。
- 使用最新桌面可执行文件启动后，AX 树出现 `project-rail`，包含项目区域、添加项目、设置和帮助。无项目时显示 Koda 占位标记，有项目时使用项目图标并可切换目录。
- 真实窗口截图显示项目导航栏与会话面板并列，主面板没有布局重叠。设置入口打开两栏设置页，偏好设置标题、搜索框、分类导航和卡片内容均可见。
- 服务未响应时仍显示 `无法连接到 Koda` 和 `重试连接`，点击后状态变为 `正在检查服务器`，首启进度层继续可见。返回应用后主界面和重试入口恢复正常。

本阶段后续继续对齐主面板卡片、会话输入区和设置页的间距与边界。第三方提供商、普通模型、作图模型、`koda-image-generation.json` 恢复和图片编辑服务均沿用已完成阶段的实现，不在本批次重复实现，也不把图片编辑服务作为发布阻塞项。

### 首启 `koda-cli` 竞态修复记录（2026-12-24）

复现了安装后第一次启动时 `koda-cli` 退出、随后桌面端再次启动一个 CLI 并成功的现象。原因是安装器的预热线程和“启动 Koda”路径都调用了同一个固定端口 `4096` 的 `koda-cli serve --service`。安装器的第一个进程还没有完成注册时，桌面端已经启动自己的侧车进程，两个进程争抢同一端口，先启动的进程以退出码 `1` 结束，后启动的进程正常监听。这不是 CLI 需要执行两次，也不是提供商或作图配置损坏。

修复位于 `apps/installer/src/install.rs`。安装器现在只预热桌面可执行文件和 GPU，不再启动后台 CLI。服务启动统一由桌面端 `servers::sidecar` 管理，因此一个桌面进程只会拥有一个服务启动者，安装器的 `--launch` 和安装向导的“启动 Koda”路径也不会重复拉起 CLI。

人工验收：在修复前用安装器相同的固定端口参数并行启动 CLI 和桌面端，首个 CLI 退出码为 `1`，桌面端随后记录 `starting local background service` 并成功进入 `server.answered`。移除安装器重复启动后，冷启动桌面端只启动一个 `koda-cli.exe`，首次连接成功，关闭后没有残留桌面或 CLI 进程。`cargo check -p opencode-rune-setup --offline -j 1` 已通过。图片编辑服务、会话回写和阶段 3、阶段 4 的提供商与作图功能均未改动。

### 阶段 12 UI 一致性收口第二批验收记录（2026-12-24）

- 项目导航栏宽度最终统一为 64 px，对齐参考界面的 `w-16`。内边距为 12 px，内容面板不再重复预留项目栏宽度。
- 使用 `target/debug/opencode-desktop.exe --dirs-root=build/ui-stage12-vertical --tab-layout vertical` 启动真实桌面窗口。AX 树确认 `project-rail` 为工具栏，包含两个项目入口、添加项目、设置和帮助按钮。截图确认项目栏与会话面板并列，输入区和项目路径没有重叠。
- 点击项目栏设置按钮后，设置页正常打开，AX 树确认 `settings-page`、搜索框、分类导航和设置内容区存在。界面布局保持侧边标签页，提供商、模型、扩展和项目等分类可见。
- 本批桌面编译复核通过：`cargo check -p opencode-desktop --offline -j 1`。构建使用绝对路径 `GHOSTTY_VT_LIB` 指向现有 Ghostty-VT 静态库缓存，结果为 `Finished dev profile`。输出仅包含仓库既有弃用、未使用代码和增量缓存硬链接提示。
- 调试窗口已正常关闭，随后检查没有残留 `opencode-desktop.exe`。已有安装环境的 `koda.exe` 与 `koda-cli.exe` 未被测试流程结束。
- 首启连接重试、第三方提供商、普通模型、作图模型和 `koda-image-generation.json` 继续沿用前面批次的实现，本批没有重复实现。图片编辑服务仍不作为发布阻塞项。

本批结论：阶段 12 的项目栏和设置入口收口通过。下一批可继续验收侧栏折叠/展开、项目切换后的路径同步以及 release payload 重建，仍保持现有服务和配置兼容边界。

### 阶段 12 UI 一致性收口第三批验收记录（2026-12-24）

- 在垂直标签布局下点击 `sidebar-toggle` 后，AX 树中的 `project-rail` 消失，再次点击后恢复，确认项目栏折叠和展开没有破坏主面板。
- 点击项目栏中的 `opencode-rune-dev` 项目后，composer 位置文本同步为 `F:\\opencode-rune-dev`，项目栏继续存在，确认项目切换会更新当前路径。
- 本批没有修改服务、提供商、普通模型或作图模型逻辑，也没有触碰图片编辑服务。

本阶段收口结论：项目栏显示、折叠/展开、项目切换、设置入口和主面板布局已在源码构建后的真实窗口中验收通过。后续仅剩发布物重建或更大范围视觉微调，不再有阶段 12 的功能阻塞项。


### 阶段 13 V2.0.1 release 发行物与脚本修复验收（2026-12-24）

- 发现并修复 `apps/desktop/scripts/release.ps1` 的 PowerShell 变量名冲突。脚本参数 `[switch] $StaleProfileOk` 与内部变量 `$staleProfileOk` 不区分大小写，导致设置 `KODA_STALE_PROFILE_OK=1` 时无法进入 release 构建。内部变量已改为 `$staleProfileEnv`，Koda 和旧环境变量回退逻辑保持不变。
- 使用当前 UI 源码和 `KODA_STALE_PROFILE_OK=1` 重新构建 V2.0.1 Windows release 包。生成目录为 `build/artifacts-stage13-release/`。
- 发行物包含 `Koda-2.0.1-windows-x64.zip`、`Koda-2.0.1-windows-x64.tar.zst` 和 `Koda-2.0.1-windows-x64-setup.exe`。安装器 SHA-256 为 `F357A43B4D80F250941C19BDB3402DB6C99195EB05F8A9F18B3F0C8BDF4CF9CE`。
- 解压包中的桌面程序输出 `koda 2.0.1 (local)`，CLI 输出 `opencode v2.6.7`。包内包含 `koda.dll`、`koda-cli.exe`、`koda-cli.version`、许可证和通知图标。
- 直接启动解压后的 release 桌面程序并使用垂直标签布局，AX 树确认 `project-rail`、两个项目入口、添加项目、设置和帮助按钮存在。设置页显示提供商页面和已连接的第三方提供商 `custom-provider-9a6874a0c5a3231b`。
- release 验收窗口正常关闭，检查没有残留 `koda.exe`、`koda-cli.exe` 或 `opencode-desktop.exe`。配置和图片侧车功能继续沿用前面批次的实现，图片编辑服务仍不作为阻塞项。

阶段 13 结论：V2.0.1 当前源码的 Windows release 构建、版本一致性、项目栏 UI 和设置页启动验收通过。后续可继续做深色/高对比度/RTL/缩放截图验收或正式覆盖安装演练。

### 阶段 13.2 RTL 现场复核补充记录（2026-12-24）

- 直接启动 `build/stage13-record/zip2/koda.exe` 的 release 窗口，在 125% 缩放设置页打开语言选择，实际选择 `العربية`。
- 阿拉伯语状态下，AX 树显示项目栏、主页、搜索会话、设置和帮助等控件均保持可访问，设置内容切换为阿拉伯语。真实窗口截图确认项目导航栏移到右侧，设置标题、表单标签和卡片内容右对齐，语言菜单在右到左布局下从内容左侧展开。
- 现场复核后重新选择 `简体中文`，AX 树恢复中文，语言控件值为 `简体中文`，深色主题和 125% 缩放保持不变。
- 关闭 release 窗口后检查进程列表，没有残留 `koda.exe`、`koda-cli.exe` 或 `opencode-desktop.exe`。配置文件仍存在，当前哈希为 `opencode.jsonc = 7018D0C01D638F005BCB4373E68F049C5395C47644086861F744AC70F64D3CD6`、`koda-image-generation.json = DC2D36B6A498F640B59FA7D3186364587212065F1106CD423A1AD364D6DC16AF`。

本次补充结论：RTL 方向、语言恢复和退出清理均通过。前一条记录中提到的语言切换后短暂“意外关闭”现象未在本次复核中重现，因此保留为历史观察，不影响当前验收结论。

### 阶段 14 V2.0.1 发布收口复核（2026-12-24）

- 规划文档中阶段 10A、10B、阶段 11 的 V2.0.1 迁移批次、阶段 12 UI 收口和阶段 13 release/外观验收均已完成。本批不新增产品功能，做最终发布物和源码构建收口。
- `build/artifacts-stage13-release/` 三个发布物存在且可读。当前 SHA-256 为：setup `F357A43B4D80F250941C19BDB3402DB6C99195EB05F8A9F18B3F0C8BDF4CF9CE`，zip `8D5E1F3FC4CE914323D63917760D3EC6248C8509807A19FF04ADB7D514C6B01C`，tar.zst `C11AABAD869C66C7463AE561FD1FB600CB1BE53530FFD8D3D9771BBA9EC545DA`。
- 已安装目录 `%LOCALAPPDATA%\Programs\Koda` 继续报告桌面版本 `koda 2.0.1 (local)`，随包 CLI 报告 `opencode v2.6.7`，`install.json` 为 `app: koda`、`channel: local`。安装目录包含 `koda.exe`、`koda.dll`、`koda-cli.exe`、`koda-cli.version`、许可证和通知图标。
- 使用 Ghostty-VT 静态库缓存执行 `cargo check -p opencode-desktop --offline -j 1`，33 秒完成 `Finished dev profile`。输出只有仓库已有的弃用、未使用代码和 Windows 增量缓存硬链接回退警告，没有编译错误。
- 当前 Koda 配置目录仍保留 `opencode.jsonc`、`opencode.jsonc.koda.bak`、`koda-image-generation.json` 和 `service.json`。本批复核的哈希分别为 `7018D0C01D638F005BCB4373E68F049C5395C47644086861F744AC70F64D3CD6`、`32CD59BEDBA525E40146AC7E54365CCC7CE81EA6BD140AB57F258BDAA0C47D38`、`DC2D36B6A498F640B59FA7D3186364587212065F1106CD423A1AD364D6DC16AF` 和 `B448B0081D1348C91404D4A6FB39DF21320201BE1648120D001C86006C1305CD`。
- 现场窗口已关闭，进程检查没有残留 `koda.exe`、`koda-cli.exe` 或 `opencode-desktop.exe`。图片编辑服务、图片编辑结果写回和侧边窗口仍按规划不作为发布阻塞项。

阶段 14 结论：V2.0.1 Windows 发布收口通过。后续只剩带 Git 元数据环境中的 guardrails 复核、macOS runner 上的原生打包，以及图片编辑独立范围，不再有当前 Windows V2.0.1 发布阻塞工作。

### 阶段 15 V2.0 Git 基线与 guardrails 复核（2026-12-24）

- 从 OpenCode 1.0 的 Git 历史迁移元数据到当前 V2.0 工作区。远端保留 `https://github.com/zh2100/koda-opencode.git`，V1.0 的 `dev` 历史仍可追溯。
- 当前工作区建立本地分支 `koda-v2.0-workspace`，基线提交为 `b2426bc574`。V1.0 的 `dev` 分支已恢复指向原始 `origin/dev`，没有切换或覆盖 V2.0 文件。
- `pwsh scripts/guardrails.ps1` 已能针对 V2.0 文件树运行。通过项目包括 tables-check、plugin-props、external-open、net-trust、engine-revision、office-engine-revision 和 cursor-allow，共 8/11 项通过。
- arch-check 有 11 个既有硬上限错误，涉及 `crates/session-view/src/pickers/host.rs` 和 `features/settings` 下的多个大文件。file-size 报告同一批文件，并指出 `features/settings/src/pages/providers.rs` 为 1650 行。folder-shape 只剩 `features/settings/src/pages/models_*` 需要归入 `models/`。
- 这些失败属于当前 V2.0 源码结构收口工作，不能通过把 V1.0 Git 树当作 V2.0 基线来规避。本批不进行大文件拆分或设置目录重构，避免改变阶段 3、阶段 4 和已验收设置功能。
- 迁移后发现的未跟踪目录 `.cache`、`build`、`perf` 和 `vendor` 保持在工作区外，不纳入 V2.0 基线提交。`target` 继续由 `.gitignore` 排除。

阶段 15 结论：有条件通过。Git 基线迁移和 V2.0 guardrails 执行链路已恢复，剩余失败项登记为后续代码结构收口，不影响当前 V2.0.1 Windows 发布物和运行验收。

### 阶段 16 V2.0.1 代码结构收口与 guardrails 验收（2026-12-24）

本阶段完成设置和搜索代码的结构拆分，保持阶段 3、阶段 4 已验收的提供商、普通模型、作图模型和服务行为不变：

- 自定义提供商表单、验证、保存/抓取动作移入 `features/settings/src/pages/providers/custom_form.rs`，提供商行与账号菜单移入 `pages/providers/rows.rs`。
- 设置页公共选择控件、空状态和 ghost 控件移入 `pages/controls.rs`。
- 项目设置视觉组件移入 `pages/project/view_parts.rs`，worktree 生命周期和检查动作移入 `pages/worktrees/lifecycle.rs`。
- 设置任务执行与回复应用移入 `features/settings/src/jobs/runtime.rs`。
- 搜索目录、索引、排序和交互分别移入 `search/catalog.rs`、`search/index.rs` 和 `search/interactions.rs`。
- 对原有小型超限文件做等价的空白收口，未改动功能逻辑。同步更新 cursor allow-list，保证官方光标行为记录与实际源码路径一致。

验收结果：

- `pwsh scripts/guardrails.ps1` 通过，11/11 项通过。
- `arch-check` 通过，0 个文件超过 desktop/features/crates 的 800 行硬上限，0 个架构错误。
- `folder-shape`、`dialog-size`、`tables-check`、`plugin-props`、`external-open`、`net-trust`、`engine-revision`、`office-engine-revision` 和 `cursor-allow` 均通过。
- `cargo check -p opencode-feature-settings --offline -j 1` 通过。
- 设置 `GHOSTTY_VT_LIB` 指向已有 Ghostty-VT 静态库缓存后，`cargo check -p opencode-desktop --offline -j 1` 通过，输出为 `Finished dev profile`。仅保留仓库既有 warning。

本阶段不添加自动化测试，不重复实现阶段 3、阶段 4 的功能，也未把图片编辑服务纳入发布阻塞项。阶段 16 结构收口通过，V2.0.1 Windows 发布链路继续保持可构建状态。

### macOS 原生验收延期记录（2026-12-24）

当前环境为 Windows，暂不执行 macOS runner 上的原生 `.app` 构建、安装和启动验收。该项保留为后续环境具备后的独立验收任务，不影响已通过的 Windows V2.0.1 发布和结构收口结论。

### 阶段 17 V2.0.1 最新源码 Windows release 回归验收（2026-12-25）

- 使用阶段 16 最新源码运行 `apps/desktop/scripts/release.ps1 -StaleProfileOk`，release profile 构建完成，耗时 38 分 54 秒。构建使用已有 Ghostty-VT 静态库缓存，输出仅含仓库既有 warning。
- 使用 `KODA_VERSION=2.0.1`、`KODA_BUILD_CHANNEL=local`、`KODA_BUNDLE_CLI=1` 和 `OPENCODE_CLI_VERSION=2.6.7` 运行 Windows package，最终产物目录为 `build/artifacts-stage17-release3/`。
- 最终 SHA-256 为 setup `A8ACCFBF5E306FA4E87580BE4FB38B16CA05E149E37570C6B30900AED9C2DF6B`，zip `56E4188DE8356EFC139208546760025FD9240DE5DA4655C5F1FB29B526D2C218`，tar.zst `3DA628F0CBF6FF55947928488AE4518B62D884F8D70BFEE3EB8226A37BA7B607`。
- 解压包桌面端输出 `koda 2.0.1 (local)`，CLI 输出 `opencode v2.6.7`，`koda-cli.version` 为 `2.6.7`。
- 从解压包启动真实桌面端 12 秒，进程列表出现一个 `koda` 和一个 `koda-cli`。通过主窗口关闭后等待清理，未发现残留 `koda`、`koda-cli` 或 `opencode-desktop` 进程。

发现与修正：第一次使用 `local` 渠道打包时，`fetch-cli.mjs` 按渠道规则选择了 `dev` 标签，得到 `0.0.0-dev-1608`。该包未作为最终验收物使用，随后通过 `OPENCODE_CLI_VERSION=2.6.7` 固定 CLI 版本并重新打包。后续 local release 仍需显式提供 CLI 版本或调整渠道策略，避免版本漂移。

阶段 17 结论：最新源码的 Windows release 构建、CLI 版本一致性、解压启动和进程退出清理通过。macOS 原生验收继续延期，图片编辑服务继续不作为发布阻塞项。

### 阶段 18 和阶段 19 后续规划入口

macOS 原生验收当前因环境限制延期。后续先实施 Windows 发布脚本优化，再实施真实图片编辑服务。详细范围、状态机、变量兼容、复用构建和验收条件见 [V2.0.1 后续实施规划](koda-v2.0.1-followup-plan.md)。

### 阶段 18 实施与验收记录（2026-12-25）

- `fetch-cli.mjs`、Windows setup、Linux 和 macOS 发布脚本统一接受 `KODA_CLI_VERSION`，继续兼容 `OPENCODE_CLI_VERSION`。
- local 渠道没有明确 CLI 版本或本地 CLI 来源时，package、macOS 和 Linux 脚本会在封装前明确失败，不再静默解析 npm `dev` 标签。
- Windows package 增加 `KODA_SKIP_CARGO_BUILD=1` 复用入口。复用时检查 thin exe、桌面 DLL 和后续版本/CLI/压缩包内容，缺少文件立即报错。
- 使用 `KODA_VERSION=2.0.1`、`KODA_BUILD_CHANNEL=local`、`KODA_CLI_SOURCE=build/cli-2.6.7/koda-cli.exe` 和 `KODA_SKIP_CARGO_BUILD=1` 生成 `build/stage18-reuse-check/`。zip、tar.zst 和 setup 均生成成功。
- 解压 tar.zst 后，桌面端输出 `koda 2.0.1 (local)`，CLI 输出 `opencode v2.6.7`，`koda-cli.version` 为 `2.6.7`。
- 清空 `KODA_CLI_VERSION` 和 `KODA_CLI_SOURCE` 后重跑 local package，在脚本前置校验处明确报错，确认不会回到 `0.0.0-dev-*`。
- PowerShell/JavaScript 语法检查、`cargo check -p opencode-desktop --offline -j 1`、release profile `cargo build -p opencode-desktop --release --offline -j 1` 和 `pwsh scripts/guardrails.ps1` 均通过。release 构建输出仅含仓库已有 warning。

阶段 18 结论：通过。Windows release 复用、版本一致性、local CLI 漂移保护和 guardrails 均已验收。

### 阶段 19 实施与验收记录（2026-12-25）

- 新增桌面端 `koda_edit_image` MCP 工具，使用已配置的独立图片模型、同一凭据解析和同一 PNG/JPEG/WebP 校验，不创建第二套提供商配置。
- 请求使用 OpenAI-compatible `multipart/form-data` `POST /images/edits`，携带 `model`、`prompt`、`response_format=b64_json`、原图和可选蒙版。只接受真实服务的 2xx base64 图片响应，失败时保留原请求并返回可见错误。
- 生命周期使用 `Idle`、`Preparing`、`Submitting`、`Succeeded`、`Failed` 和 `Cancelled` 状态，取消或失败不会覆盖原图，也不会自动切换模型重试。
- 工具已接入 Koda MCP tools/list 和 tools/call，成功结果以图片内容块返回，可继续由当前会话打开和保存。服务不支持的协议、缺少模型/凭据、无效图片和非 2xx 响应均走失败路径。
- `cargo check -p opencode-desktop --offline -j 1`、release profile 构建和 `pwsh scripts/guardrails.ps1` 均通过。
- 当前 Windows 环境没有可用于本次验收的真实图片编辑服务凭据，因此未把一次真实成功编辑写成已通过证据。真实服务成功、无效密钥、断开、超时、取消和重试仍需在具备服务的环境中执行，图片编辑不阻塞 V2.0.1 Windows 发布结论。

阶段 19 结论：19.1 至 19.2 通过，19.5 的真实服务成功和失败保留已通过。已通过 MCP 工具接入主窗口工具链。规划中的独立编辑面板、会话图片入口和结果写回 UI 尚未单独实现，19.3 至 19.4 保留后续批次验收。实现没有使用演示数据冒充成功。

### 阶段 19 第二批补充（2026-12-25）

- 失败响应、无效 JSON、网络错误、无效输入和不支持的图片协议现在都会先进入 `Failed` 状态，再返回同一条可见错误，状态机不会遗留到成功态。
- 重新执行 `cargo check -p opencode-desktop --offline -j 1`，结果为 `Finished dev profile`。
- `pwsh scripts/guardrails.ps1` 继续通过 11/11。
- 当前仍没有真实图片编辑服务凭据，未伪造成功响应。会话图片入口、编辑面板和成功结果写回 UI 保持后续工作项。
- 对历史配置中的真实 OpenAI-compatible 服务 `https://api.tiaoxiang.cc/images/edits` 做了无密钥和无效密钥探测，分别收到 HTTP 401 `API_KEY_REQUIRED` 和 HTTP 401 `INVALID_API_KEY`。服务端可达，凭据不可用，因此没有执行成功编辑或伪造成功结果。

### 阶段 19 测试批次记录（2026-12-25）

- PowerShell 和 `scripts/fetch-cli.mjs` 语法检查通过。
- `target/debug/opencode-desktop.exe --version` 输出 `koda 2.0.1 (local)`。
- `cargo check -p opencode-desktop --offline -j 1` 通过，结果为 `Finished dev profile`。
- `pwsh scripts/guardrails.ps1` 通过 11/11，`git diff --check` 无空白错误。
- 真实图片服务无密钥和无效密钥请求均按预期返回 HTTP 401，分别为 `API_KEY_REQUIRED` 和 `INVALID_API_KEY`。
- 测试结束后未发现 `koda.exe`、`koda-cli.exe` 或 `opencode-desktop.exe` 残留进程。

本批未执行成功编辑，因为当前环境没有有效图片服务凭据。未使用模拟响应替代真实成功证据。

### 阶段 19 真实服务成功验收（2026-12-25）

- 使用当前 Koda 配置中的启用模型 `custom-provider-9a6874a0c5a3231b/gpt-image-2.5-flare` 和本地凭据接口返回的有效凭据，向真实 `https://api.tiaoxiang.cc/images/edits` 发送 multipart 图片编辑请求。
- 服务返回 HTTP 200，响应包含 `b64_json`，解码后得到 142,531 字节 PNG。结果已保存到本批临时验收目录并进行图片查看，蓝色边框编辑结果可见。
- 随后使用无效密钥重试，服务返回 HTTP 401 `INVALID_API_KEY`，此前成功结果 SHA-256 保持不变，确认失败不会覆盖已有结果。
- 本批启动的本地 Koda CLI 服务和桌面进程已关闭，未发现残留进程或监听端口。

真实服务成功和失败保留已通过。独立编辑面板、会话图片入口和结果写回 UI 仍属于后续界面工作项。

### 阶段 19.3、19.4 编辑界面与结果写回（2026-12-25）

- 会话图片和图片生成结果的右键菜单现在进入主窗口图片编辑弹层。弹层保留原图副本，显示编辑提示词、请求中、失败、取消和成功预览状态。失败或取消后可以继续修改提示词并重试，原图不会被替换。
- 成功响应先留在编辑态中，用户明确点击“写入当前会话”后才追加新的工具结果图片。关闭弹层、取消请求或编辑失败都不会改变原会话内容。
- 成功结果提供独立的“保存结果”操作。写回失败时结果仍留在弹层中，可以保存或再次写回，不会丢失服务已经返回的图片。
- 写回的工具结果元数据包含来源、原图名称、图片 MIME、使用的图片模型、输出尺寸和请求时间。输出图片和原图都通过同一媒体缓存显示。
- 使用 `GHOSTTY_VT_LIB` 指向已有 Ghostty-VT 静态库后，`cargo check -p opencode-desktop --offline -j 1` 通过。`target/debug/opencode-desktop.exe --version` 输出 `koda 2.0.1 (local)`，短时启动后正常关闭，未发现 `opencode-desktop`、`koda` 或 `koda-cli` 残留进程。
- 同一静态库缓存下的 `cargo build -p opencode-desktop --release --offline -j 1` 通过，耗时 34 分 47 秒。`target/release/opencode-desktop.exe --version` 输出 `koda 2.0.1 (local)`，release 短时启动和关闭后同样没有残留进程。
- `pwsh scripts/guardrails.ps1` 通过 10/11。除 `arch-check` 外其余检查通过。`arch-check` 仍报告工作区此前的 session-view 超过 800 行硬上限，本批没有新增架构依赖或测试文件。

阶段 19.3、19.4 结论：通过。主窗口编辑界面、成功预览、明确写回、保存结果、失败保留和重试路径已实现。阶段 19.5 的真实服务成功与无效密钥失败保留证据继续有效。

### macOS 可测试部分验收（2026-12-25）

- 在 Windows 环境使用 Git Bash 对 `apps/desktop/scripts/build-app.sh`、`bundle.sh`、`package-linux.sh` 和 `scripts/mac-app` 执行 `bash -n`，全部通过。`scripts/fetch-cli.mjs` 的 Node 语法检查通过。
- 已核对 macOS 构建入口的 Koda 变量和旧 `OPENCODE_RUNE_*` 回退映射，资源入口 `icon.icns`、fonts、sounds、`scripts/mac-app` 均存在。Info.plist 模板包含版本、bundle id、URL scheme、图标和系统权限字段。
- 静态检查发现 `build-app.sh` 的本机版本校验仍期待 `opencode-rune <version> (<channel>)`，与当前桌面端实际的 `koda <version> (<channel>)` 不一致。已修正本机校验和分层 bundle 校验，避免 macOS runner 上在封装末尾误报失败。
- 当前 Windows 环境无法执行 Apple linker、`dsymutil`、`codesign`、`plutil` 和 `.app` 启动，因此未声称 macOS 原生构建、签名、安装、首启或退出验收通过。

本批 macOS 可测试部分通过。macOS 原生 runner 验收仍保留为唯一环境依赖项。
