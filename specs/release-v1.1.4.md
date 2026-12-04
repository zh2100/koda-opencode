# Koda v1.1.4 发布说明

## 更新内容

- 健康检查暂时失败时，仅保留同一服务器此前确认的界面布局，避免布局回退造成侧边栏意外展开。离线时不保留其他服务能力开关；切换到其他服务器不会继承该布局记录，正常健康响应仍更新布局。
- Windows 桌面端的 HTTPS 供应商请求增加系统代理解析，按目标 origin 合并并发查询并短期缓存；保留显式代理配置和 `NO_PROXY` 绕过规则，代理解析错误仍作为请求失败处理，不增加无条件重试。
- 将代理环境变量工具集中到 Core，CLI 保留原导出入口。
- 包含此前 v1.1.3 的聊天文件链接、截图附件保留、项目目录和安全诊断修复。

## 本次验证

- App：115 个文件，962 项测试通过、0 项失败；覆盖临时离线时保持布局、不同服务器隔离、能力开关关闭和健康响应重置。
- Core：Windows 供应商代理专项测试通过，覆盖按 origin 解析、并发复用、直连、显式代理、`NO_PROXY` 和请求级覆盖；SessionRunner 217 项回归通过。
- App、Core、CLI、Desktop 类型检查通过。
- App 首轮与其他验证并行运行时，i18n parity 测试超时；单独重跑完整 App 测试后全部通过。Bun 仍输出既有 `directory mismatch` 警告，重跑退出码为 0。
- 验证使用隔离环境，不读取真实用户密钥、配置或会话数据库，不调用真实供应商，不重启用户 App 或 Server。

上述测试未覆盖截图对应场景的 GUI 挂载验收，也未验收真实 Windows 系统代理、VPN 或供应商网关。当前改动针对健康检查导致的布局回退和 Windows 代理支持，不保证解决所有侧边栏展开原因或“与提供商通信失败”。

## 构建与下载

由 `koda-release.yml` 在 GitHub 构建以下五个平台：

| 系统    | 架构                           | 格式                |
| ------- | ------------------------------ | ------------------- |
| Windows | x64                            | `.exe`              |
| macOS   | Apple Silicon ARM64、Intel x64 | `.dmg`、`.zip`      |
| Linux   | x64、ARM64                     | `.AppImage`、`.deb` |

流程检查最终安装包中的原生锁模块，并校验更新文件版本、资产大小和摘要；全部平台成功后才发布完整 Release、更新文件和 `SHA256SUMS.txt`。构建校验不等于各系统完整 GUI 实机验收。

- [构建记录](https://github.com/zh2100/koda-opencode/actions/workflows/koda-release.yml)
- [v1.1.4 下载页（发布完成后可用）](https://github.com/zh2100/koda-opencode/releases/tag/v1.1.4)

Windows x64 内置 GDAL，其他平台不内置。macOS 未配置 Developer ID 签名时使用对应架构 DMG 手动更新。源码提交、GitHub 发布和本机安装是不同步骤；本次操作不会自动替换或重启用户当前运行的程序。
