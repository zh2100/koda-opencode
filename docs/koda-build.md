# Koda 构建说明

本文说明 `opencode-rune` 工作区的本地开发构建、Windows 安装包构建、CLI 捆绑、Web 构建和发布前检查。

文档中的命令以 Windows PowerShell 为主。仓库路径假定为 `F:\opencode-rune-dev`。在其他系统上请将路径和脚本后缀替换为对应形式。

## 1. 构建产物

仓库中的程序名称和安装后的名称不同。

| 组件 | Cargo 包或脚本 | 构建后名称 | 作用 |
| --- | --- | --- | --- |
| 桌面应用 | `opencode-desktop` | `opencode-desktop.exe` | 开发和直接运行的桌面程序 |
| Windows 安装目录 | `apps/installer/scripts/package.ps1` | `koda.exe`、`koda.dll` | 安装包中的 Koda 桌面程序 |
| Koda CLI 服务 | `scripts/fetch-cli.mjs` 或 `KODA_CLI_SOURCE` | `koda-cli.exe` | 桌面应用启动的 `serve --service` 服务 |
| Windows 安装器 | `opencode-rune-setup` | `Koda-<版本>-windows-<架构>-setup.exe` | 安装、注册和更新桌面程序 |
| Web 应用 | `opencode-web` | `target/web/` | 浏览器运行的 WebGPU 页面 |

Windows release 安装目录应至少包含以下文件。

```text
koda.exe
koda.dll
koda-cli.exe
koda-cli.version
notification-icon.png
LICENSE
THIRD_PARTY_NOTICES.md
```

`koda.exe` 会先从自身所在目录查找 `koda-cli.exe`。发布包缺少该文件时，应用会回退到系统 PATH 或用户安装目录，安装后的机器没有单独安装 CLI 时就无法启动服务。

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

首次构建需要下载 crates、Rune git 依赖和可能的 npm CLI 包。先确认 Cargo 能解析整个工作区。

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
| `KODA_VERSION` | 应用版本，例如 `2.0.1` |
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

### 6.1 使用已验证 CLI 构建本地 release 安装包

下面的流程适合用户验收和离线重建。`KODA_CLI_SOURCE` 指向已经验证过的 CLI 文件，避免构建时从 npm 的 dev tag 取到不同版本。

```powershell
Set-Location F:\opencode-rune-dev

$env:KODA_VERSION = '2.0.1'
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
$env:KODA_VERSION = '2.0.1'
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

桌面 release 输出已经通过独立流程验证时，可以跳过 Cargo 桌面构建，只重新生成安装 payload 和安装器。

```powershell
$env:KODA_VERSION = '2.0.1'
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
```

设置 `KODA_ONE_FILE=1` 或 `KODA_PGO_GENERATE=1` 时，脚本会改为查找 `opencode-desktop.exe`。缺少文件时应取消 `KODA_SKIP_CARGO_BUILD`，不要手工复制不匹配的二进制。

### 6.3 ARM64 安装包

```powershell
$env:KODA_VERSION = '2.0.1'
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
$env:KODA_VERSION = '2.0.1'
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_BUNDLE_CLI = '1'

pwsh apps/installer/scripts/package.ps1 `
  -Out 'build\artifacts-koda-setup-only' `
  -Profile release `
  -Arch x64 `
  -Payload 'build\signed\Koda-2.0.1-windows-x64.tar.zst'
```

脚本会检查 payload 中是否存在 `koda-cli.exe`。如果 payload 是有意不带 CLI 的开发包，必须明确设置 `KODA_BUNDLE_CLI=0`，不要让缺少 CLI 的文件被误当作 release 包。

### 6.5 安装包输出

成功后，`-Out` 目录包含以下三个文件。

```text
Koda-<版本>-windows-<架构>-setup.exe
Koda-<版本>-windows-<架构>.tar.zst
Koda-<版本>-windows-<架构>.zip
```

`.tar.zst` 是更新器优先使用的 payload。`.zip` 是兼容旧更新路径的格式。setup 内嵌 `.tar.zst`，安装器和更新器使用同一套文件。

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
$tar = (Resolve-Path 'build\artifacts-koda-local\Koda-2.0.1-windows-x64.tar.zst').Path
tar.exe -tf $tar
```

检查 ZIP 时可以直接查看条目。

```powershell
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path 'build\artifacts-koda-local\Koda-2.0.1-windows-x64.zip'))
$zip.Entries | Select-Object -ExpandProperty FullName
$zip.Dispose()
```

计算发布记录需要的 SHA-256。

```powershell
Get-ChildItem 'build\artifacts-koda-local' -File |
  ForEach-Object { Get-FileHash $_.FullName -Algorithm SHA256 }
```

### 8.2 使用 setup 安装到指定目录

setup 支持 per-user 安装，不需要管理员权限。`--dir` 可用于隔离验证目录。

```powershell
$setup = (Resolve-Path 'build\artifacts-koda-local\Koda-2.0.1-windows-x64-setup.exe').Path
$dest = 'F:\opencode-rune-dev\build\install-koda-verify'
$log = 'F:\opencode-rune-dev\build\install-koda-verify.log'

& $setup --silent --dir $dest --log $log
Start-Sleep -Seconds 5
Get-Content $log
```

setup 可能在启动最后的写盘检查后才完成日志。若日志仍在增长，等待它写出 `installed` 或 `replaced the installed version` 后再继续验证。

常用参数如下。

| 参数 | 作用 |
| --- | --- |
| `--silent` 或 `/S` | 无界面安装 |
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
koda 2.0.1 (local)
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

## 10. Linux 和 macOS 构建入口

Linux native 包使用 `apps/desktop/scripts/package-linux.sh`。它会生成 AppImage、DEB 和 RPM，并按架构捆绑 CLI。

```bash
export OPENCODE_RUNE_VERSION=2.0.1
export OPENCODE_RUNE_BUILD_CHANNEL=local
export KODA_CLI_VERSION=2.6.7
export OPENCODE_RUNE_BUNDLE_CLI=1

cargo build --release -p opencode-desktop
apps/desktop/scripts/package-linux.sh \
  target/release/opencode-desktop \
  build/artifacts-koda-linux
```

macOS 应用包入口是 `apps/desktop/scripts/build-app.sh`。开发安装使用 `apps/desktop/scripts/dev.sh`。

```bash
export KODA_VERSION=2.0.1
export KODA_BUILD_CHANNEL=local
export KODA_CLI_VERSION=2.6.7
export KODA_BUNDLE_CLI=1

apps/desktop/scripts/build-app.sh build/artifacts-koda-macos
```

macOS 和 Linux release 构建同样要求固定 CLI 版本。生产签名由发布工作流完成，本地构建不应伪造发布签名。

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


