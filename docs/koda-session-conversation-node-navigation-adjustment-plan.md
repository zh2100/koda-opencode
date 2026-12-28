# Koda 会话节点导航调整方案

> 本文保留早期实施基线。2026-12-28 之后的导航行为、请求统计、个人设置和验证结果见[会话圆点导航与长上下文提醒](koda-session-navigation-input-alerts.md)。

## 1. 调整目的

本方案用于配合 [Koda 配置完全隔离规划实施方案](koda-config-isolation-plan.md)，调整会话节点导航在服务重启、配置迁移、图片附件和多 profile 场景下的实现边界。

调整不改变会话节点导航的产品目标，也不把配置逻辑引入 `crates/session-view`。节点轨道仍然是会话时间线的轻量投影，配置归属和服务发现由桌面端及服务层负责。

本方案记录规划边界及当前实现状态；本轮源码已按本方案接入生命周期、历史请求和桌面会话 overlay，未修改配置、安装包或用户数据。

### 1.1 当前实现对齐

原导航方案的第一批基础代码已经存在，服务生命周期已通过宿主 generation 和历史请求钩子接入；基础 fixture 验收已经完成，媒体边界和完整恢复验收仍待完成：

- `session-view` 已有按 `transcript_source_id + session_id` 隔离的 `NavigationStore`；
- 已有 `TargetState`、`NavigationState`、投影 generation、`Marks::ViewportSnapshot` 和 `Tx::scroll_key_to(...)` 接线；
- 当前轨道仍使用 `EqualSpacing`，桌面会话页已接入 overlay，并完成宽窗口、窄窗口隐藏、浅色主题、重连 fixture 渲染和点击跳转验证；单实例预览卡片已接入共享状态机，但真实窗口预览验收、二维联动、真实高度地图和真实服务重连恢复验收尚未完成；
- 预览指针路径包含 350ms 悬停延迟、键盘聚焦即时打开和 80ms 节点到卡片离开缓冲；卡片仍由共享 popover 定位，完整真实窗口 hover/focus/离开路径验收保留为后续手工步骤；
- 当前节点数据仍以附件/工具/错误布尔标记为主，没有把媒体路径写入节点缓存；
- profile ID 仍保留在桌面端连接 scope；共享层已接收宿主 `service_generation`，但仍没有强制的 `window_scope_id` 能力。

因此，本轮已完成最小的宿主生命周期接入：共享层只保存 source/session/generation，桌面端复用现有重连世代和历史分页入口，并将导航 overlay 接入实际会话页；profile 仍属于配置隔离后的宿主连接生命周期。

## 2. 复评结论

会话节点导航的基础功能与配置隔离没有直接冲突。以下能力可以继续在共享 `session-view` 内独立实施：

- 用户回合节点摘要
- 等距节点轨道
- 当前节点判定
- 点击跳转
- 悬停预览
- 键盘、触摸和响应式布局
- 节点动画

以下能力可以先定义接口，但需要等待配置隔离的服务边界稳定后再进行完整实现和验收：

- 服务重连和会话恢复
- 历史分页与流式输出联合验收
- 生图结果作为会话附件进入节点摘要
- 图片附件异步高度测量
- Release、Debug 和迁移后的最终发布验收

共享层只接收稳定的 source/session 身份和宿主提供的 generation；它不解释 profile 名称、配置目录或服务注册来源。profile 切换由宿主转换为 source 变化或 scope generation 失效。

## 3. 调整后的边界

### 3.1 `session-view` 的职责

`session-view` 只处理以下内容：

- `Transcript` 到节点摘要的投影
- 节点与稳定消息 ID 的关系
- 节点与当前投影 row key 的关系
- 轨道布局、当前节点、预览和动画
- 历史、流式和滚动恢复事件的状态转换
- 附件存在性、加载状态和错误状态的轻量标记

`session-view` 不处理以下内容：

- Koda 或 OpenCode 配置路径
- `OPENCODE_CONFIG_DIR` 和服务环境变量
- API KEY、凭据存储和提供商保存
- 生图 API 请求
- 服务注册文件读取
- 配置迁移和 profile 选择
- 绝对文件路径形式的图片存储

### 3.2 桌面端和服务层的职责

桌面端和服务层负责：

- 选择当前 Koda profile
- 建立和切换服务连接
- 产生服务 scope 和 generation
- 将会话、投影和媒体事件发送给 `session-view`
- 将生图结果转换为 Koda 媒体引用或会话附件
- 在服务失效时停止旧 scope 的异步更新

## 4. 调整后的作用域模型

### 4.1 导航作用域

原方案使用 `transcript_source_id + session_id` 作为共享层的主要隔离键。配置完全隔离后，桌面端可以在不暴露配置概念的前提下，为这个 scope 增加宿主侧生命周期代数：

```text
NavigationScope {
    transcript_source_id,
    session_id,
    service_generation,
}
```

字段规则如下：

- `transcript_source_id` 标识当前会话来源，不使用 OpenCode 配置路径代替
- `session_id` 保持会话的稳定身份
- `service_generation` 由宿主维护，标识当前服务连接世代，服务重启或服务替换后递增

`koda_profile_id` 不进入共享 `session-view` 的公共 `NavigationScope`。如果桌面端需要记录 profile，profile 应保留在宿主的连接 scope 中，并映射为新的 `transcript_source_id` 或递增的 `service_generation`。只有确认同一 source/session 在多个独立窗口之间发生状态污染时，才增加最小的 `window_scope_id`；不能为了配置隔离提前扩大 `TimelineHost`。

实现顺序：

1. 保持现有 source/session scope，完成基础导航、等待状态和布局快照；
2. 当前已在桌面端接入 `service_generation`，并让旧 generation 的导航、投影和历史效果失效；
3. 若实际验证发现同一 source/session 的多个窗口互相污染，再增加窗口维度；
4. profile ID 只用于宿主和服务层的连接审计、日志和验收矩阵，不作为节点身份、row key 或共享视图的配置字段。

### 4.2 Scope 失效规则

以下事件会使旧导航请求失效：

- Koda profile 切换，若它导致当前 source 或服务 generation 变化
- 服务实例替换
- 服务 generation 变化
- 会话关闭
- 会话被删除
- Transcript source 变化
- 配置迁移导致的会话来源重建

旧 scope 的历史加载、布局测量、动画和预览事件必须被丢弃，不能更新新 scope。若 profile 切换没有改变 source 或 generation，宿主仍必须明确确认连接确实未替换，不能仅凭 profile 名称强制清空共享节点状态。

## 5. 调整后的事件契约

### 5.1 新增宿主事件

节点导航不读取配置路径，而是接收桌面端已经归属完成的生命周期事件。以下是宿主到共享层的概念事件；它们不要求一次性全部扩展 `TimelineHost`：

```text
SessionSourceEvent
├── Connected { source_id, session_id, service_generation }
├── Reconnected { source_id, session_id, service_generation }
├── Replaced { old_generation, new_generation }
├── MigrationStarted
├── MigrationCompleted { source_id }
├── MediaAttached { message_id, media_ref, generation }
├── SessionClosed
└── SessionUnavailable { reason }
```

profile 信息可以在桌面端事件日志或连接管理器中保留，但不下沉为 `session-view` 的配置字段。`MigrationStarted` 和 `MigrationCompleted` 只用于阻止旧 scope 继续写入状态，不传递配置文件内容。

### 5.2 异步事件规则

历史加载、流式更新、附件加载、图片测量、预览计时器和动画 tick 必须携带：

- `NavigationScope`
- 或至少携带 `service_generation`、`projection_generation` 和 `layout_generation`

事件到达时先验证 scope，再执行状态转换。验证失败时直接丢弃，不显示为用户错误。

## 6. 图片附件调整

### 6.1 节点身份

节点身份仍然使用用户消息 ID。图片文件路径不能参与节点身份、排序或缓存键。

### 6.2 附件引用

节点摘要只保存以下轻量字段：

```text
AttachmentSummary {
    media_ref,
    mime,
    loading_state,
    failed,
}
```

禁止保存：

- `%TEMP%\\opencode\\images` 绝对路径
- Koda 配置目录绝对路径
- OpenCode 工作区绝对路径
- 图片 Base64 原文

`media_ref` 必须由当前 Koda 服务生成或确认。生图结果进入会话后，桌面端负责把结果转成 Koda 媒体引用，再交给 `Transcript` 和节点摘要。

### 6.3 附件 row key

附件 row key 继续以当前投影提供的稳定 key 为准。节点导航可以优先选择投影中实际出现的附件 row，再回退到用户气泡 row。不能根据文件名猜测 `ui-{message_id}` 一定存在，也不能把路径名作为 row key。

### 6.4 图片测量

图片加载和尺寸变化只触发受影响回合及其后续布局快照失效：

- 不改变节点 ID
- 不改变正文滚动 anchor
- 不触发服务请求
- 不读取其他 profile 的媒体文件
- 不把图片路径写入节点缓存

## 7. 调整后的实施阶段

### 阶段 0  作用域和配置边界冻结

工作内容：

- 记录 Koda profile、服务 generation、Transcript source 和 session ID
- 确认 `session-view` 不读取配置路径
- 确认图片节点只使用媒体引用
- 保留短会话、长会话、附件、错误、流式和服务重连样本

验收边界：输出作用域矩阵，确认节点状态不包含 OpenCode 路径或 API KEY。

### 阶段 1  节点摘要和作用域存储

工作内容：

- 将节点缓存绑定到 `NavigationScope`
- 移除无读取方的全局 rail 状态
- 增加 session、source 和 generation 的失效规则；profile 只保留在桌面端连接 scope
- 保持节点摘要只保存轻量字段

验收边界：两个 source、两个会话之间不会相互污染节点状态；两个 profile 的隔离由宿主连接和服务发现验收，不能用共享视图读取配置路径来证明。

### 阶段 2  projection、目标 row 和几何刷新

工作内容：

- 继续使用 `Projection`、`RowSpec`、`Marks` 和 `Ends`
- 目标状态使用 `Ready`、`WaitingForProjection`、`WaitingForHistory` 和 `Unavailable`
- 目标映射携带 projection generation；viewport 和 row 几何使用独立的 layout/geometry generation
- 不引入配置路径或服务查询到节点模块

验收边界：目标 row 失效、服务 generation 变化、layout generation 过期和会话关闭时，旧请求不会继续滚动或更新节点。

### 阶段 3  静态轨道和基础交互

工作内容：

- 等距轨道
- 当前节点
- 点击跳转
- 键盘和触摸路径
- 窄窗口隐藏和节点密度降级

验收边界：与服务配置无关的基础交互可以在 fixture、故事页面和真实会话中保持一致。

### 阶段 4  预览和动画

工作内容：

- 单实例预览卡片
- 键盘聚焦预览
- 二维节点联动
- reduced-motion
- source/service scope 切换时的动画取消；profile 切换通过宿主 scope 变化传入

验收边界：配置迁移、服务重连和 profile 切换不会留下旧预览或旧动画。

### 阶段 5  服务重连集成

当前状态：最小 generation 接口、历史分页钩子和桌面会话接线已接入；配置隔离后的完整服务注册、profile 切换和运行验收仍待完成。

已完成或保留的工作内容：

- 桌面端从现有运行时版本和重连世代生成 `service_generation`
- 服务 generation 变化时使旧导航缓存、投影目标和 pending 效果失效
- 通过 `TimelineHost` 历史 generation/loading/request 钩子连接向上分页
- 不把 profile 名称、配置路径或服务注册文件下沉到 `session-view`
- 保留可恢复的 session ID 和正文 anchor
- 等待新 projection 后重新计算当前节点

验收边界：重启 Koda 服务不会把 OpenCode 会话投影到 Koda，也不会让旧服务事件改变当前轨道。

### 阶段 6  历史、流式和附件集成

工作内容：

- 复用 `Ends` 的历史恢复和底部跟随
- 流式输出只更新当前回合动态状态
- 生图结果使用 Koda `media_ref`
- 图片附件加载状态进入节点标记
- 图片尺寸变化进入布局 generation

验收边界：历史插入、流式增长和图片加载不会让正文跳动，节点不会引用旧 OpenCode 临时路径。

### 阶段 7  TranscriptMap 和真实高度地图

工作内容：

- 复用当前 projection 和 Marks 的只读几何
- 图片、代码块、工具结果和流式文本使用布局 generation
- `Estimating`、`Partial`、`Ready` 和 `EqualSpacing` 回退保持不变

验收边界：图片异步加载只校准轨道，不修改正文滚动位置和节点身份。

### 阶段 8  Release、Debug 和迁移后的发布验收

工作内容：

- Release 和 Debug profile 并存运行
- Koda 与 OpenCode 同时存在不同配置和会话
- 一次性迁移前后比较节点和附件状态
- 覆盖安装、冷启动、服务重连和退出清理

验收边界：Koda 节点只显示当前 Koda profile 的会话，迁移后旧 OpenCode 目录不再参与运行时读取。

## 8. 验收矩阵

### 8.1 Profile 隔离

- OpenCode 配置中存在 provider 时，Koda 不会自动生成对应节点或会话
- Koda profile 切换后，旧 profile 的节点缓存被隔离
- Debug 和 Release 同时打开时，节点状态和服务 generation 不相互覆盖
- Koda 服务重启后，旧服务事件不再更新轨道

### 8.2 会话恢复

- 重开会话后节点顺序与 Transcript 一致
- 历史加载后旧节点插入正确位置
- 向上加载历史不会改变当前正文 anchor
- 流式输出不会重复创建用户节点
- 服务重连后只使用新 projection

### 8.3 图片和附件

- Koda 生图结果以 Koda media ref 进入会话
- 节点显示附件标记，不保存绝对路径
- 图片加载失败只标记当前回合，不破坏其他节点
- 图片高度变化不会触发正文跳动
- 删除或改名 OpenCode 临时目录不会影响 Koda 已保存的图片引用

### 8.4 交互和视觉

- 轨道不改变正文宽度和换行
- 节点点击、键盘和触摸共享同一导航状态机
- 预览和动画在会话切换时清理
- reduced-motion 不产生连续动画
- 100%、125%、150% DPI 和窄窗口下不遮挡 Composer、滚动条或正文
- 共享视图不读取 Koda 或 OpenCode 配置目录，profile 隔离由服务连接验收提供证据

## 9. 风险和回滚

### 风险

- 服务 generation 没有传入节点事件，旧异步结果覆盖新轨道
- 配置迁移改变了 session source，导致导航状态无法恢复
- 图片附件仍携带旧绝对路径
- 多 profile 使用同一服务注册或同一缓存
- 图片加载完成后重新布局造成正文跳动

### 回滚

- 节点布局从 `TranscriptMap` 回退到 `EqualSpacing`
- 预览和动画可以独立关闭，保留节点摘要和点击跳转
- 附件标记失败时保留基础节点，不删除正文消息
- 服务重连失败时保留已知节点并显示 `Unavailable`
- 回滚不得重新读取 OpenCode 配置或 OpenCode 临时图片路径

## 10. 发布判定

会话节点导航在配置隔离场景下满足以下条件后才算完成：

- 宿主连接 scope 绑定 Koda profile 和 service generation；共享节点状态只验证 source/session 与 generation
- `session-view` 不读取 Koda 或 OpenCode 配置文件
- Koda 与 OpenCode 会话不会混入同一节点轨道
- 服务重连、历史分页和流式输出不会污染节点状态
- 生图结果使用 Koda 媒体引用
- 节点缓存不保存绝对路径或图片数据
- Release、Debug 和迁移后的会话均有手工验收证据
- 失败时可以回退到已验证的等距轨道

## 11. 与原方案的对应关系

本调整方案不替换原会话节点导航方案，而是对以下部分进行收口：

| 原方案内容 | 调整方案 |
| --- | --- |
| `NavigationScope` | 保持 source/session 为共享层身份；桌面端已提供 `service_generation`，不下沉 `koda_profile_id` |
| 服务重连 | 从普通恢复场景提升为配置隔离后的独立阶段 |
| 图片附件 | 从显示标记扩展为 Koda media ref 约束 |
| 历史和流式集成 | 增加旧 scope 事件丢弃规则 |
| `TranscriptMap` | 增加图片媒体加载和 layout/service generation 作为布局失效条件；profile 由宿主映射为 scope 变化 |
| 发布验收 | 增加 Release、Debug、迁移和 OpenCode 并行场景 |

原方案关于节点粒度、轨道视觉、预览卡片、二维动画、`EqualSpacing` 回退和不修改服务端 API 的规定继续有效。

## 12. 当前执行建议

原方案批次 A 以及批次 B 中的作用域、目标状态、静态轨道和基础点击跳转已经落地，本方案阶段 5 的最小 generation/历史钩子也已接入，并完成基础 fixture 渲染验收。阶段 4 的预览和二维动画、阶段 7 的 `TranscriptMap`、真实图片媒体边界、真实服务重连/profile 切换和完整发布验收仍待实施。任何新增的 profile 或 service generation 字段，应先落在桌面端连接 scope，再通过最小事件或 generation 校验传入共享层。
