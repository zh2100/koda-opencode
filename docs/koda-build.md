# Koda 构建说明

本文说明 `opencode-rune` 工作区的本地开发构建、Windows 安装包构建、CLI 捆绑、Web 构建和发布前检查。

文档中的命令以 Windows PowerShell 为主。仓库路径假定为 `F:\opencode-rune-dev`。在其他系统上请将路径和脚本后缀替换为对应形式。

## 1. 构建产物

仓库中的程序名称和安装后的名称不同。

| 组件 | Cargo 包或脚本 | 构建后名称 | 作用 |
| --- | --- | --- | --- |
| 桌面应用 | `opencode-desktop` | `opencode-desktop.exe` | 开发和直接运行的桌面程序 |
| Windows 安装目录 | `apps/installer/scripts/package.ps1` | `koda.exe`、`koda.dll` | 安装包中的 Koda 桌面程序 |
| Windows 内置浏览器 | `apps/browser-engine/scripts/package-windows.ps1` | `koda-browser.tar.zst` | 与桌面程序配套的浏览器引擎和 CEF 运行库 |
| Windows Office 预览 | `apps/office-engine/scripts/package-windows.ps1` | `koda-office.tar.zst` | 侧边栏只读预览 `.docx`、`.xlsx`、`.pptx` |
| Koda CLI 服务 | `scripts/fetch-cli.mjs` 或 `KODA_CLI_SOURCE` | `koda-cli.exe` | 桌面应用启动的 `serve --service` 服务 |
| Windows 安装器 | `opencode-rune-setup` | `Koda-<版本>-windows-<架构>-setup.exe` | 安装、注册和更新桌面程序 |
| Web 应用 | `opencode-web` | `target/web/` | 浏览器运行的 WebGPU 页面 |

Windows release 安装目录应至少包含以下文件。

```text
koda.exe
koda.dll
koda-browser.tar.zst
koda-office.tar.zst
koda-cli.exe
koda-cli.version
notification-icon.png
LICENSE
THIRD_PARTY_NOTICES.md
```

`koda.exe` 会先从自身所在目录查找 `koda-cli.exe`。发布包缺少该文件时，应用会回退到系统 PATH 或用户安装目录，安装后的机器没有单独安装 CLI 时就无法启动服务。

Ultra 自动委派已经封存，不属于当前构建。历史隔离 Windows x64 调试构建的固定源码版本、构建与回滚记录见 [Ultra 开发预览](koda-ultra-preview.md#构建配套-cli)。常规发布沿用原 CLI。

## 2. 环境准备

### 2.1 Windows 必需工具

安装并确认以下工具可用。

| 工具 | 要求 | 检查命令 |
| --- | --- | --- |
| Git | 可访问仓库和 Rune 依赖 | `git --version` |
| Rustup | 使用仓库锁定的 Rust 工具链 | `rustup --version` |
| Rust | `rust-toolchain.toml` 指定 `1.99.1` | `rustc --version` |
| Cargo | 随 Rust 工具链安装 | `cargo --version` |
| MSVC Build Tools | C++ 编译工具和 Windows SDK | `where.exe cl`、`where.exe link` |
| PowerShell | `pwsh` 7 推荐，Windows PowerShell 也可执行部分脚本 | `$PSVersionTable.PSVersion` |
| Bun 或 Node.js | Bun 优先，Node.js 需要 18 或更高版本 | `bun --version` 或 `node --version` |
| Windows tar | Windows 10/11 自带 `tar.exe` | `tar.exe --version` |

Rustup 会根据仓库根目录的 `rust-toolchain.toml` 自动选择工具链。也可以提前安装并补齐组件。

```powershell
rustup toolchain install 1.99.1
rustup component add clippy rustfmt --toolchain 1.99.1
rustup target add wasm32-unknown-unknown
```

Windows release 构建使用 `x86_64-pc-windows-msvc`。构建 ARM64 时还需要对应的 MSVC ARM64 工具和 Rust target。

```powershell
rustup target add aarch64-pc-windows-msvc
```

### 2.2 Web 构建的额外工具

Web 构建需要与 `Cargo.lock` 中版本一致的 `wasm-bindgen-cli`。先查看锁定版本，再安装对应版本。

```powershell
Select-String -Path Cargo.lock -Pattern '^name = "wasm-bindgen"$' -Context 0,1
cargo install wasm-bindgen-cli --version <Cargo.lock中的版本> --locked
```

### 2.3 依赖和网络

首次构建需要下载 crates、Rune git 依赖和可能的 npm CLI 包。Windows release 打包还需要 `curl.exe`、支持 Zstandard 的 Windows `tar.exe` 和 MSVC 的 `editbin.exe`。引擎使用独立的 `apps/browser-engine/Cargo.lock`，首次打包会从 `cef-builds.spotifycdn.com` 获取固定版本的 CEF 并校验 SHA-256。离线重建需提前缓存这些依赖。先确认 Cargo 能解析整个工作区。

```powershell
Set-Location F:\opencode-rune-dev
cargo metadata --format-version 1 --no-deps --locked | Out-Null
cargo fetch --locked
```

`Cargo.toml` 中所有 `anomalyco/rune` 依赖和 patch 必须使用同一个 revision。若本地 Rune checkout 不存在，先准备与 `Cargo.toml` 相同 revision 的 Rune 源码，再重新执行 `cargo metadata`。不要让 `rune`、`rune-kit`、`rune-theme-opencode` 或 patch 依赖混用不同 revision。

## 3. 构建前的通用设置

在 PowerShell 中进入仓库根目录。

```powershell
Set-Location F:\opencode-rune-dev
```

默认 Cargo 输出位于 `target/`。需要将构建文件放到其他磁盘时，可以设置 `CARGO_TARGET_DIR`。

```powershell
$env:CARGO_TARGET_DIR = 'D:\koda-target'
```

本地开发通常使用 `KODA_*` 变量。旧脚本仍接受对应的 `OPENCODE_RUNE_*` 别名，但同一构建不要混用两套变量。

PowerShell 环境变量会留在当前窗口中。开始新的 release 构建前，先清除可能来自旧构建的开关，特别是 `KODA_BUNDLE_CLI=0`。

```powershell
Remove-Item Env:KODA_BUNDLE_CLI, Env:OPENCODE_RUNE_BUNDLE_CLI, Env:KODA_SKIP_CARGO_BUILD, Env:OPENCODE_RUNE_SKIP_CARGO_BUILD -ErrorAction SilentlyContinue
```

常用变量如下。

| 变量 | 用途 |
| --- | --- |
| `KODA_VERSION` | 应用版本，例如 `2.0.2` |
| `KODA_BUILD_CHANNEL` | 构建通道，例如 `local`、`dev`、`beta` 或 `stable` |
| `KODA_CLI_VERSION` | 要下载的 CLI 精确版本 |
| `KODA_CLI_SOURCE` | 已有 `koda-cli.exe` 的绝对路径，优先用于离线或已验证构建 |
| `KODA_BUNDLE_CLI` | `1` 捆绑 CLI，`0` 跳过 CLI |
| `KODA_SKIP_CARGO_BUILD` | `1` 复用已有 release 桌面输出 |
| `KODA_SYMBOLS` | `1` 保留行号信息并输出 PDB |
| `KODA_ONE_FILE` | `1` 生成单文件桌面程序，默认 release 安装包使用 thin exe 加 DLL |
| `KODA_PGO_GENERATE` | `1` 生成 PGO 训练程序，不可作为最终安装包使用 |
| `KODA_STALE_PROFILE_OK` | `1` 允许 release.ps1 使用过期 PGO profile |
| `KODA_WINDOW_TITLE` | 窗口标题，默认是 `Koda` |
| `KODA_BUNDLE_ID` | Windows 注册和数据目录使用的 bundle id |
| `KODA_URL_SCHEME` | URL scheme，默认是 `koda` |

## 4. 本地开发构建

### 4.1 标准 debug 构建

直接运行桌面程序。

```powershell
cargo run -p opencode-desktop -- --live --plugin-hot
```

开发构建默认启用 `knobs`、`office` 和 `stories`。只需要核心界面时，可以减少 feature 数量。

```powershell
cargo run --profile dev-fast -p opencode-desktop --no-default-features --features knobs -- --live --plugin-hot
```

### 4.2 推荐的快速开发循环

仓库提供 Windows 快速脚本。

```powershell
pwsh scripts/dev-fast.ps1
```

连接已经运行的 Koda 服务时，可以传入服务地址。

```powershell
pwsh scripts/dev-fast.ps1 --server http://127.0.0.1:4096
```

需要 Office 预览时启用 `office`。

```powershell
pwsh scripts/dev-fast.ps1 -Office
```

快速脚本使用 `dev-fast` profile，跳过默认的 stories 和 Office，除非显式启用。插件代码可以通过 `plugins/` 热加载，不需要重新编译 Rust。

### 4.3 直接构建不同 Cargo profile

| profile | 命令 | 用途 |
| --- | --- | --- |
| `dev` | `cargo build -p opencode-desktop` | 调试和完整堆栈 |
| `dev-fast` | `cargo build --profile dev-fast -p opencode-desktop` | 日常编辑、编译、运行 |
| `release-quick` | `cargo build --profile release-quick -p opencode-desktop` | 快速优化构建 |
| `release-thin` | `cargo build --profile release-thin -p opencode-desktop` | 接近发布速度的性能检查 |
| `perf` | `cargo build --profile perf -p opencode-desktop` | 带少量符号的性能分析 |
| `release` | `apps/desktop/scripts/release.ps1` | 发布程序和安装包 |

`release` 使用 fat LTO 和一个 codegen unit，完整构建需要较多时间和内存。日常修改不要直接用它循环编译。

## 5. Windows release 桌面构建

### 5.1 使用 release.ps1

推荐通过脚本构建。脚本会选择目标 triple、应用 PGO profile，并检查 profile 是否过期。

```powershell
pwsh apps/desktop/scripts/release.ps1 `
  -Target x86_64-pc-windows-msvc `
  -Package opencode-desktop
```

输出位于以下目录。

```text
target\x86_64-pc-windows-msvc\release\opencode-desktop.exe
```

需要保留 PDB 时设置 `KODA_SYMBOLS=1`。

```powershell
$env:KODA_SYMBOLS = '1'
pwsh apps/desktop/scripts/release.ps1 -Target x86_64-pc-windows-msvc -Package opencode-desktop
```

如果 PGO profile 已过期，优先重新训练。只做功能验证而不关心性能时，可以显式允许继续构建。

```powershell
pwsh apps/desktop/scripts/release.ps1 `
  -Target x86_64-pc-windows-msvc `
  -Package opencode-desktop `
  -StaleProfileOk
```

### 5.2 Windows ARM64

```powershell
pwsh apps/desktop/scripts/release.ps1 `
  -Target aarch64-pc-windows-msvc `
  -Package opencode-desktop
```

ARM64 构建不能在 x64 机器上执行应用的 `--version` 运行检查。打包脚本会保留文件检查，并跳过无法在当前架构运行的步骤。

## 6. Windows 安装包构建

`package.ps1 -Profile release` 先按目标架构编译仓库内的浏览器引擎，生成包含 CEF 和引擎程序的完整压缩包。引擎版本来自 `apps/browser-engine/Cargo.lock` 和 `crates/browser-pane/src/installer.rs` 的 `ENGINE_REVISION`，目前为 `156.0.26.36`。本机架构还会通过 `--print-cef-dir` 检查引擎能否加载。交叉打包跳过这一步。

脚本还会按 `apps/office-engine/Cargo.lock` 和 `features/office/src/engine/installer.rs` 中的 `OFFICE_ENGINE_REVISION` 编译独立的 Office 预览引擎，目前为 `0.5.1.2`。首次构建需要获取 BetterOffice、y-crdt 等依赖。本机架构会通过 `--version` 核对引擎版本和通信协议版本。

编译桌面程序时，脚本通过 `KODA_BROWSER_BUNDLE` 和 `KODA_OFFICE_BUNDLE` 分别写入目标架构、引擎版本、字节数和 SHA-256，无需手工设置。安装器、ZIP 和更新包都将 `koda-browser.tar.zst` 和 `koda-office.tar.zst` 放在 `koda.exe` 旁边。`-Profile dev` 和单独执行桌面 `release.ps1` 沿用原来的引擎来源。

Koda 会在后台或首次打开浏览器时准备浏览器引擎，首次预览 Office 文档时准备 Office 引擎。两者从本地归档安装，校验成功后才启用，后续复用版本、信任标记和必要文件均匹配的缓存。两个引擎随桌面版本更新，不查询上游 `stable.json`。缺少可用缓存且压缩包损坏时，请用完整安装包修复。浏览器预计增加约 130～150 MB，Office 引擎和解压缓存另占空间。

Office 预览支持未加密的 `.docx`、`.xlsx` 和 `.pptx`，文件上限为 256 MiB。可选中日韩字体包仍按需下载，离线且未缓存时，部分字符可能无法正确显示。

### 6.1 使用已验证 CLI 构建本地 release 安装包

下面的流程适合用户验收和离线重建。`KODA_CLI_SOURCE` 指向已经验证过的 CLI 文件，避免构建时从 npm 的 dev tag 取到不同版本。

```powershell
Set-Location F:\opencode-rune-dev

$env:KODA_VERSION = '2.0.2'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_SOURCE = (Resolve-Path 'build\cli\koda-cli.exe').Path
$env:KODA_BUNDLE_CLI = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-local' `
  -Profile release `
  -Arch x64
```

没有现成 CLI 文件时，可以固定 npm CLI 版本，让脚本下载并捆绑它。

```powershell
$env:KODA_VERSION = '2.0.2'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_VERSION = '2.6.7'
$env:KODA_BUNDLE_CLI = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-local' `
  -Profile release `
  -Arch x64
```

local channel 在启用 CLI 捆绑时必须设置 `KODA_CLI_VERSION` 或 `KODA_CLI_SOURCE`。release profile 不允许 `KODA_BUNDLE_CLI=0`，否则脚本会直接失败。开发包可以使用 `-Profile dev`，但这种包不适合作为用户安装包发布。

### 6.2 复用已经构建的桌面程序

已有一次完整的 release 打包输出时，可以复用配套的桌面程序和两个引擎压缩包，只重新生成安装 payload 和安装器。首次接入任一引擎时必须完整打包一次。

```powershell
$env:KODA_VERSION = '2.0.2'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_SOURCE = (Resolve-Path 'build\cli\koda-cli.exe').Path
$env:KODA_BUNDLE_CLI = '1'
$env:KODA_SKIP_CARGO_BUILD = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-local' `
  -Profile release `
  -Arch x64
```

`KODA_SKIP_CARGO_BUILD=1` 只允许复用脚本要求的 release 文件。默认 thin release 需要以下文件。

```text
target\x86_64-pc-windows-msvc\release\opencode-desktop-thin.exe
target\x86_64-pc-windows-msvc\release\opencode_desktop_app.dll
target\koda-browser\package-x64\OpenCode-Browser-Engine-156.0.26.36-windows-x64.tar.zst
target\koda-office\package-x64\OpenCode-Office-Engine-0.5.1.2-windows-x64.tar.zst
```

设置 `KODA_ONE_FILE=1` 或 `KODA_PGO_GENERATE=1` 时，脚本会改为查找 `opencode-desktop.exe`，仍需要两个配套引擎包。设置 `CARGO_TARGET_DIR` 后，上述 `target` 随之改变。缺少文件或桌面内嵌的版本、架构、大小或哈希不匹配时，取消 `KODA_SKIP_CARGO_BUILD` 并重新完整打包。

### 6.3 ARM64 安装包

```powershell
$env:KODA_VERSION = '2.0.2'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_VERSION = '2.6.7'
$env:KODA_BUNDLE_CLI = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-local-arm64' `
  -Profile release `
  -Arch arm64
```

### 6.4 用已有 payload 生成安装器

签名流程通常先构建并签名安装目录，再用签名后的 `.tar.zst` 生成 setup。`-Payload` 模式只生成 setup，不重新构建应用。

```powershell
$env:KODA_VERSION = '2.0.2'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_BUNDLE_CLI = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-setup-only' `
  -Profile release `
  -Arch x64 `
  -Payload 'build\signed\Koda-2.0.2-windows-x64.tar.zst'
```

脚本默认检查 payload 中是否存在 `koda-cli.exe`。release 模式还会读取 `koda.exe` 同目录下的浏览器和 Office 引擎压缩包，与 `koda.dll`（单文件版为 `koda.exe`）中的记录核对。签名和重新封装时请保持两个压缩包原样。缺少任一引擎的旧版 payload 需要完整重建。

### 6.5 安装包输出

成功后，`-Out` 目录包含以下三个文件。

```text
Koda-<版本>-windows-<架构>-setup.exe
Koda-<版本>-windows-<架构>.tar.zst
Koda-<版本>-windows-<架构>.zip
```

Koda 2 Windows 更新器使用 `.tar.zst` 完整包，`.zip` 用于便携运行。setup 内嵌 `.tar.zst`，安装器和更新器使用同一套文件。打包后请按[签名与发布流程](koda-updates.md)生成清单并发布到指定 GitHub 分支。

## 7. CLI 捆绑和版本规则

### 7.1 从 npm 下载

直接调用下载脚本时，target 必须使用以下值之一。

```text
windows-x64
windows-arm64
darwin-x64
darwin-arm64
linux-x64
linux-arm64
```

Windows x64 示例。

```powershell
node scripts/fetch-cli.mjs `
  --target windows-x64 `
  --dest build\cli `
  --version 2.6.7
```

脚本会校验 npm tarball 的 SHA-512 integrity，并写入以下两个文件。

```text
build\cli\koda-cli.exe
build\cli\koda-cli.version
```

不传 `--version` 时，脚本依次读取 `KODA_CLI_VERSION`、`OPENCODE_CLI_VERSION` 和 channel 对应的 tag。local channel 默认会映射到 dev tag，因此 local release 构建不要省略精确版本或 source。

### 7.2 从本地 CLI 文件捆绑

`KODA_CLI_SOURCE` 必须指向可执行的 `koda-cli.exe`。打包脚本会执行其 `--version`，将解析出的版本写到 `koda-cli.version`。如果 source 目录中存在 CLI 使用的 Windows native 文件，脚本也会一起复制。

```powershell
$env:KODA_CLI_SOURCE = (Resolve-Path 'D:\validated-cli\koda-cli.exe').Path
$env:KODA_BUNDLE_CLI = '1'
```

### 7.3 运行时查找顺序

发布版桌面程序按以下顺序解析服务 CLI。

1. 安装目录旁的 `koda-cli.exe`
2. 用户安装的 Koda CLI 或系统 PATH
3. 找不到时返回 `Koda service runtime not found`

找到捆绑 CLI 后，桌面程序会读取 `koda-cli.version`，再将二进制复制到用户数据目录的版本目录。Windows release 默认数据目录为 `%APPDATA%\koda`，CLI staging 目录为 `%APPDATA%\koda\cli\<版本>-x64`。

## 8. 安装和验证

### 8.1 检查归档内容

先检查 `.tar.zst`。必须看到 `koda-cli.exe` 和 `koda-cli.version`。

```powershell
$tar = (Resolve-Path 'build\artifacts-koda-local\Koda-2.0.2-windows-x64.tar.zst').Path
tar.exe -tf $tar
```

检查 ZIP 时可以直接查看条目。

```powershell
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path 'build\artifacts-koda-local\Koda-2.0.2-windows-x64.zip'))
$zip.Entries | Select-Object -ExpandProperty FullName
$zip.Dispose()
```

计算发布记录需要的 SHA-256。

```powershell
Get-ChildItem 'build\artifacts-koda-local' -File |
  ForEach-Object { Get-FileHash $_.FullName -Algorithm SHA256 }
```

### 8.2 使用 setup 安装到指定目录

setup 为当前用户安装，不需要管理员权限。请先阅读 `apps/installer/assets/notice.zh-CN.txt`。静默安装仅在已获授权时传入 `--accept-notice 1`。未确认或声明版本不匹配时退出码为 2。`--dir` 只指定文件位置，仍会登记当前用户的快捷方式、协议和卸载信息。请在没有同产品安装的独立账户中验证；升级须使用原安装目录。

```powershell
$setup = (Resolve-Path 'build\artifacts-koda-local\Koda-2.0.2-windows-x64-setup.exe').Path
$dest = 'F:\opencode-rune-dev\build\install-koda-verify'
$log = 'F:\opencode-rune-dev\build\install-koda-verify.log'

Start-Process -Wait -FilePath $setup -ArgumentList "--silent --accept-notice 1 --dir `"$dest`" --log `"$log`""
Get-Content $log
```

setup 可能在启动最后的写盘检查后才完成日志。若日志仍在增长，等待它写出 `installed` 或 `replaced the installed version` 后再继续验证。

常用参数如下。

| 参数 | 作用 |
| --- | --- |
| `--silent` 或 `/S` | 无界面安装，需先关闭运行中的 Koda |
| `--accept-notice 1` | 静默模式确认第 1 版软件声明，交互模式仍需手动勾选 |
| `--dir <目录>` | 指定安装目录 |
| `--log <文件>` | 写入安装日志 |
| `--desktop-shortcut` | 创建桌面快捷方式 |
| `--launch` | 安装结束后启动 Koda |

### 8.3 验证版本和服务进程

```powershell
$install = 'F:\opencode-rune-dev\build\install-koda-verify'
Get-ChildItem $install -File | Select-Object Name,Length
Get-Content (Join-Path $install 'koda-cli.version')
& (Join-Path $install 'koda.exe') --version
& (Join-Path $install 'koda-cli.exe') --version
```

预期结果类似以下内容。

```text
koda 2.0.2 (local)
2.6.7
```

直接启动服务进行 smoke check。服务会持续运行，验证后在前台按 `Ctrl+C` 停止。

```powershell
& (Join-Path $install 'koda-cli.exe') serve --service
```

如果桌面应用提示服务找不到，依次检查安装目录旁的 CLI 文件、`koda-cli.version` 内容和 `%APPDATA%\koda\cli` 下的 staging 文件。应用日志位于 `%LOCALAPPDATA%\koda\Logs`。

## 9. Web 构建

### 9.1 release Web 构建

以下命令构建 `wasm32-unknown-unknown`，执行 wasm-bindgen、页面生成、字体和字典复制，并输出到 `target/web`。

```powershell
pwsh scripts/web.ps1 -NoServe
```

构建完成后，使用本地服务查看页面。

```powershell
pwsh scripts/web.ps1 -NoBuild
```

默认服务地址是 `http://127.0.0.1:8790/`。需要其他端口时传入 `-Port`。

```powershell
pwsh scripts/web.ps1 -NoBuild -Port 8791
```

### 9.2 Web debug 构建和检查

```powershell
pwsh scripts/web.ps1 -Dev
pwsh scripts/web.ps1 -Check
```

`-Check` 会执行 Web Cargo check，并扫描浏览器构建中不应出现的系统时钟调用。

## 10. GitHub 多平台发布和 Unix 构建入口

### 10.1 GitHub Actions

发布前同步修改 `apps/desktop/Cargo.toml`、相关锁文件及 [Koda 工作流](../.github/workflows/koda-release.yml) 中的版本号，并确认 `koda-v<版本>` 未发布。推送源码后，显式选择 Rune 分支。默认分支同名工作流用于旧版 Electron。

```bash
gh workflow run koda-release.yml --repo zh2100/koda-opencode --ref koda-v2.0-workspace
```

工作流为 Windows、macOS、Linux 各构建 x64 和 ARM64 两个版本。Windows ARM64 使用 x64 主机交叉编译，其余使用同架构主机。每个版本都从锁定的源码构建浏览器、Office 引擎，打包时固定 CLI 版本。桌面程序使用 Cargo release 配置、ThinLTO 和 16 个代码生成单元。

Windows 和 Linux 的四项构建全部成功后，工作流创建草稿、上传 12 个包与 `SHA256SUMS.txt`，核对 GitHub 返回的包摘要，再公开发行版。macOS 各架构构建成功且发行版公开后，分别追加 DMG、ZIP 并更新校验文件。保留 Electron 的 latest 指向。Windows 安装器未签 Authenticode；macOS 使用 ad-hoc 签名，未公证。Windows 更新清单还需要在保管签名密钥的发布机上按[更新说明](koda-updates.md)单独签署。

若自动创建发行版失败，可通过 `publish_from` 和 `source_sha` 复用已成功的 Windows 和 Linux 构建。请在产物过期前、尚未创建发行版时，审阅构建提交、各任务结果和产物，再执行下方命令。标签指向原构建提交。手动恢复发布后需另行追加 macOS 包。

```bash
tag=koda-v2.0.2
git push origin "$reviewed_commit:refs/tags/$tag"
gh release create "$tag" --verify-tag --draft --latest=false --title 'Koda Rune 2.0.2' --notes 'Koda Rune 2.0.2'
gh workflow run koda-release.yml --repo zh2100/koda-opencode --ref koda-v2.0-workspace \
  -f publish_from="$run_id" -f source_sha="$reviewed_commit"

# 发行版公开后，每个成功的 macOS 架构单独运行一次，按需将 x64 改为 arm64。
gh workflow run koda-macos.yml --repo zh2100/koda-opencode --ref koda-v2.0-workspace \
  -f arch=x64 -f reuse_run="$run_id"
```

### 10.2 本地生成 Linux 和 macOS 双引擎包

在目标系统和架构的原生环境中执行。依赖见工作流的安装步骤。以下命令在 `dist/` 中生成 Linux AppImage、DEB、RPM 或 macOS DMG、ZIP。

```bash
export KODA_VERSION=2.0.2
export KODA_BUILD_CHANNEL=local
export KODA_CLI_VERSION=2.6.7
export KODA_BUNDLE_CLI=1
export KODA_APP_NAME=Koda KODA_WINDOW_TITLE=Koda
export KODA_BUNDLE_ID=koda.desktop KODA_URL_SCHEME=koda

# 按主机选择 linux 或 macos，以及 x64 或 arm64
bash scripts/koda-package.sh linux x64
```

同一构建中，`scripts/koda-package.sh` 先生成引擎归档，将版本、目标、字节数和 SHA-256 编译进应用，再调用各平台打包脚本。Linux 将归档和 CLI 放在 `usr/share/koda/`，macOS 放在 `Koda.app/Contents/Resources/`。绕过此入口单独运行桌面打包脚本时不会自动构建引擎。

## 11. 发布前检查

### 11.1 快速仓库检查

```powershell
pwsh scripts/guardrails.ps1
```

该脚本包含架构、文件大小、目录形状、对话框尺寸、表格和插件契约检查。它需要 Bun 或 Node.js 18 以上版本。

### 11.2 慢速检查

以下检查按需单独运行。

```powershell
cargo check -p session-view --examples
pwsh scripts/web.ps1 -Check
```

Clippy 入口是 `scripts/clippy.sh`，在 Git Bash 或类 Unix shell 中执行。

```bash
scripts/clippy.sh
```

本仓库不添加自动化测试。变更使用实际的 Cargo 构建、安装、启动、版本检查和 story 或 fixture 进行验证。

### 11.3 安装包验收清单

- `koda.exe --version` 与 `KODA_VERSION`、`KODA_BUILD_CHANNEL` 一致
- ZIP 和 TAR 都包含 `koda-cli.exe`
- ZIP 和 TAR 都包含 `koda-cli.version`
- ZIP、TAR 和安装目录都包含 `koda-browser.tar.zst` 和 `koda-office.tar.zst`，同一引擎的各份 SHA-256 一致
- 在没有 Office 引擎缓存的环境中，从侧边栏先打开多工作表 `.xlsx` 并切换工作表，再打开 `.docx` 和 `.pptx`，检查分页和幻灯片显示
- 在没有引擎缓存的环境中断网启动，内置浏览器能打开 `about:blank`，重启后能复用引擎
- `koda-cli.version` 与 CLI 的 `--version` 一致
- setup 静默安装成功，日志没有 unpack 或 register 错误
- 安装目录中的 `koda-cli.exe serve --service` 可以启动
- 从安装目录启动 `koda.exe` 后，服务没有回退到未知的系统 CLI
- 对最终文件计算 SHA-256 并保存到发布记录

## 12. 常见故障

| 现象 | 原因 | 处理 |
| --- | --- | --- |
| 安装后找不到 Koda CLI | payload 没有 `koda-cli.exe` | 设置 `KODA_BUNDLE_CLI=1`，并检查 ZIP/TAR 条目 |
| `Local packages must set KODA_CLI_VERSION` | local channel 没有固定 CLI 版本或 source | 设置 `KODA_CLI_VERSION` 或 `KODA_CLI_SOURCE` |
| `Release packages must include koda-cli.exe` | release 包继承了 `KODA_BUNDLE_CLI=0` | 清除该变量，或仅用 `-Profile dev` 构建开发包 |
| `payload archive ... does not contain koda-cli.exe` | 传入的签名或旧 payload 不完整 | 重新构建带 CLI 的安装目录后再使用 `-Payload` |
| `KODA_SKIP_CARGO_BUILD=1` 缺少 release 文件 | target 目录没有与 profile 匹配的桌面输出 | 取消该变量并重新执行 release 构建 |
| PGO profile stale | profile 与当前代码相差过多 | 重新训练 profile，或仅在功能验证时使用 `-StaleProfileOk` |
| `wasm-bindgen` 版本不匹配 | CLI 版本与 `Cargo.lock` 不一致 | 按锁定版本重新安装 `wasm-bindgen-cli` |
| Cargo 无法解析 Rune | 本地 checkout 缺失，或 revision 不一致 | 准备锁定 revision 的 Rune 源码，并让所有 Rune 依赖使用同一 revision |
| Windows 链接阶段失败 | MSVC 工具链、Windows SDK 或 target 不完整 | 打开 Developer PowerShell，检查 `cl`、`link` 和 `rustup target list --installed` |
| CLI 能执行 `--version`，但服务退出 | CLI 与桌面端版本不匹配或文件旁缺少 native 依赖 | 保持 `koda-cli.exe` 与 `koda-cli.version` 来自同一份 CLI，使用 `KODA_CLI_SOURCE` 重打包 |
| setup 安装后文件不完整 | 运行的是旧 setup，或 setup 内嵌旧 payload | 删除旧产物目录，重新生成 setup 并检查安装日志中的版本和目录 |

## 13. 清理构建文件

只清理指定输出目录，避免误删其他构建或验收产物。

```powershell
Remove-Item -Recurse -Force 'build\artifacts-koda-local' -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force 'target\web' -ErrorAction SilentlyContinue
```

需要完全清理 Cargo 缓存时再执行以下命令。它会触发下一次完整编译。

```powershell
cargo clean
```
