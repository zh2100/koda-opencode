# Koda 2 Windows 更新发布

## 更新来源与安装范围

客户端固定读取 `https://raw.githubusercontent.com/zh2100/koda-opencode/koda-v2.0-workspace/updates/koda/desktop/stable.json`。此文件是带 P-256/SHA-256 签名的 JSON，内层 `payload` 是被签名的原始 UTF-8 字符串。客户端不读取默认分支、`latest.yml` 或仓库的全局 latest。首次随源码提交的清单只声明版本基线，没有虚构的下载地址。

仅 `2.x.y` 正式版本参与比较，按数字比较主、次、修订号。相同版本、较低版本不会安装。预发布、非 2.x、签名错误和新版缺少本机架构时，检查报错。网络中断可在设置中重试。当前进程已就绪的更新可离线完成安装；重新启动后需要先获取签名清单，才能复用匹配的暂存文件。更新助手在主程序退出后重新验签并逐个核对文件，再替换安装目录。发布时不要覆盖已有版本的资产；需要修复时递增版本。

支持 Windows x64 和 ARM64 的标准双文件 Release 包（`koda.exe` + `koda.dll`）。保留 `KODA_BUILD_CHANNEL=local`、`KODA_BUNDLE_ID=koda.desktop`、`KODA_WINDOW_TITLE=Koda` 和 `KODA_URL_SCHEME=koda`，避免改变已有安装收据、配置与会话位置。`stable` 是更新清单的通道。仅由安装器管理、收据匹配并且可写的目录可自动替换；其他副本提供对应架构的 `-setup.exe` 链接，由用户手动安装。开发构建、隔离运行和策略禁用的安装不自动检查。macOS 和 Linux 尚未接入此 Windows 清单。

## 发布密钥

客户端固定使用 [`release-key.hex`](../features/updater/src/windows/release-key.hex) 中的公钥。对应私钥保存在发布机器当前用户的 Windows CNG 密钥库，名称 `Koda-Rune-v2-update`。签名脚本只调用密钥库，仓库和安装包不包含私钥。用受控的发布账户运行脚本，按组织规范对该账户的签名密钥做加密备份，并确认可恢复。丢失私钥后，已安装的客户端无法信任用新密钥签出的更新。

`-Initialize` 仅用于独立发行方首次建立全新信任关系。日常发布不要删除、替换公钥或重新初始化。换钥需要先用旧密钥向已有用户分发内嵌新公钥的过渡版本。此签名用于 Koda 自更新，Windows 初次安装器的 Authenticode 签名需另行安排。

## 发布顺序

**使用 GitHub Actions 发布时**，按[多平台发布说明](koda-build.md#101-github-actions)触发 Rune 分支工作流。核实运行记录的提交与发布标签指向同一提交，确认 Release 公开且包摘要匹配。将两个架构的 `.tar.zst` 和 `-setup.exe` 下载到同一个新目录，核对本地 SHA-256 和 GitHub 资产的 `digest` 后，以这个目录作为 `$out` 执行第 2 步。只执行第 3 步中的清单提交和推送，跳过重复创建 Release。签名密钥始终留在发布机上。

```powershell
$version = '2.0.3'
$out = "build/github-koda-$version"
# 使用已核实的工作流运行 ID，确认其 headSha 对应所审阅的提交。
$commit = gh run view $runId --repo zh2100/koda-opencode --json headSha --jq .headSha
pwsh scripts/koda-release-download.ps1 -Version $version -Commit $commit -Out $out
```

**手动发布时**，按以下步骤操作。

1. 在 `koda-v2.0-workspace` 分支确认本次发布源码已提交并推送，记录构建提交。按[构建说明](koda-build.md)生成安装器、`.tar.zst` 和 ZIP。每个架构的文件放在同一输出目录；脚本只收录有完整更新包与对应安装器的架构。以下以 x64 为例，版本号须替换为实际发布版本。

```powershell
$version = '2.0.3'
$out = "build/koda-$version"
$env:KODA_VERSION = $version
$env:KODA_BUILD_CHANNEL = 'local'
$env:KODA_CLI_VERSION = '2.6.7'
$env:KODA_BUNDLE_CLI = '1'
$commit = git rev-parse HEAD
pwsh apps/installer/scripts/package.ps1 -Out $out -Profile release -Arch x64
```

2. 检查并签名。仅对来源与摘要已核实的构建运行签名脚本：它会解包、检查内嵌公钥与架构、运行本机兼容的 `koda.exe --version`、计算归档和文件的 SHA-256。跨架构时必须在对应设备上另行确认 `--version`。清单应小于 12 KiB，以便通过 Windows 命令行交给助手。可用已内置更新器的 Koda 离线验证清单和本机更新包，按实际目录调整下方路径。验证命令只读取、解压和校验，不会安装。

```powershell
pwsh scripts/koda-update.ps1 -Version $version -Artifacts $out
$index = 'updates/koda/desktop/stable.json'
$stem = "$out/Koda-$version-windows-x64"
& "$env:LOCALAPPDATA/Programs/Koda/koda.exe" --verify-update-manifest $index "$stem.tar.zst" | Out-Host
if ($LASTEXITCODE -ne 0) { throw '更新包校验失败，请停止发布' }
```

3. 在同一仓库创建指向构建提交的正式 Release，标签必须是 `koda-v<版本号>`，保持旧版 Electron 的 latest 独立。确认所有发布架构均已上传且公开可下载，核对远端资产的 `digest` 和 `size` 后才提交清单。ZIP 是可选的便携包，不参与自动替换。如需显示“新功能”，在同目录 `changelog.json` 顶部加入该版本的 `desktop` 说明并一同提交；它只用于展示。

```powershell
$repo = 'zh2100/koda-opencode'
gh release create "koda-v$version" "$stem.tar.zst" "$stem-setup.exe" "$stem.zip" --repo $repo --target $commit --latest=false --title "Koda $version" --generate-notes
gh api "repos/$repo/releases/tags/koda-v$version" --jq '.assets[] | [.name,.size,.digest,.browser_download_url]'
git add -- $index
git commit -m "Publish Koda $version Windows update manifest" -- $index
git push origin HEAD:koda-v2.0-workspace
```

4. 在旧版安装器管理的副本中打开“设置 → 常规 → 更新”，手动检查或等待自动检查。GitHub Raw 有缓存，清单传播可能需要几分钟。确认下载后正常退出，再启动并核实版本、会话与引擎。安装失败可查更新缓存目录中的 `apply.log`。如果已经下载的版本存在问题，应尽快发布更高版本，回退清单无法撤销客户端已经暂存的更新。
