# Builds Koda's Windows artifacts into -Out:
#
#   Koda-<version>-windows-<arch>.tar.zst    the install folder (koda.exe, koda.dll, koda-browser.tar.zst,
#                                                     koda-office.tar.zst, the toasts' icon, the licences), the updater's windows-<arch>-zst target
#   Koda-<version>-windows-<arch>.zip        legacy DEFLATE zip of the same folder (windows-<arch> target)
#   Koda-<version>-windows-<arch>-setup.exe  the setup, with the .tar.zst payload embedded
#
#   pwsh apps/installer/scripts/package.ps1 -Out <folder> [-Profile release|dev] [-Arch x64|arm64] [-Cargo <command>] [-Payload <archive>]
#
# -Arch defaults to this machine's. Another arch cross-builds (`--target`), and the app's
# `--version` check is skipped, because this machine can't run it.
#
# -Payload builds only the setup, around an archive (.tar.zst or .zip) built before: the release
# workflow's package-windows job wraps the .tar.zst of the install folder that sign-windows signed,
# so the setup installs the same signed files the updater downloads. It writes the setup alone.
#
# Environment, as the macOS build reads it (every artifact of a build gets the same):
#   KODA_VERSION, KODA_BUILD_CHANNEL                     required; the app must report them
#   KODA_CLI_VERSION                                     exact bundled CLI version, required for local channel
#   KODA_SKIP_CARGO_BUILD                                reuse an already validated release output
#   KODA_WINDOW_TITLE                                    default "Koda"
#   KODA_BUNDLE_ID                                       default "koda.desktop"
#   KODA_URL_SCHEME                                      default "koda"
#   OPENCODE_RUNE_*                                      accepted as legacy aliases
#
# -Cargo runs cargo another way, such as a build throttle ("pwsh tools/cargo.ps1 +1.99.1").
#
# .github/workflows/release.yml runs this script in build-windows (x64 and arm64;
# the unsigned setups go to the rolling GitHub pre-release), signs the install folder through
# Azure Artifact Signing, runs it again with -Payload around the signed .tar.zst, signs that setup,
# and publishes the .tar.zst as windows-<arch>-zst, legacy .zip as windows-<arch>, and setup as
# windows-<arch>-setup.
param(
    [Parameter(Mandatory)] [string] $Out,
    [ValidateSet('release', 'dev')] [string] $Profile = 'release',
    [ValidateSet('', 'x64', 'arm64')] [string] $Arch = '',
    [string] $Cargo = 'cargo',
    [string] $Payload = ''
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'engines.ps1')

$version = if ($env:KODA_VERSION) { $env:KODA_VERSION } else { $env:OPENCODE_RUNE_VERSION }
$channel = if ($env:KODA_BUILD_CHANNEL) { $env:KODA_BUILD_CHANNEL } else { $env:OPENCODE_RUNE_BUILD_CHANNEL }
if (-not $version -or -not $channel) { throw 'Set KODA_VERSION and KODA_BUILD_CHANNEL (legacy OPENCODE_RUNE_* aliases are accepted).' }
$env:KODA_VERSION = $version
$env:KODA_BUILD_CHANNEL = $channel
$env:KODA_WINDOW_TITLE = if ($env:KODA_WINDOW_TITLE) { $env:KODA_WINDOW_TITLE } elseif ($env:OPENCODE_RUNE_WINDOW_TITLE) { $env:OPENCODE_RUNE_WINDOW_TITLE } else { 'Koda' }
$env:KODA_BUNDLE_ID = if ($env:KODA_BUNDLE_ID) { $env:KODA_BUNDLE_ID } elseif ($env:OPENCODE_RUNE_BUNDLE_ID) { $env:OPENCODE_RUNE_BUNDLE_ID } else { 'koda.desktop' }
$env:KODA_URL_SCHEME = if ($env:KODA_URL_SCHEME) { $env:KODA_URL_SCHEME } elseif ($env:OPENCODE_RUNE_URL_SCHEME) { $env:OPENCODE_RUNE_URL_SCHEME } else { 'koda' }
# Keep the legacy names populated for the upstream-compatible runtime and old helper scripts.
$env:OPENCODE_RUNE_VERSION = $version
$env:OPENCODE_RUNE_BUILD_CHANNEL = $channel
$env:OPENCODE_RUNE_WINDOW_TITLE = $env:KODA_WINDOW_TITLE
$env:OPENCODE_RUNE_BUNDLE_ID = $env:KODA_BUNDLE_ID
$env:OPENCODE_RUNE_URL_SCHEME = $env:KODA_URL_SCHEME
$cliVersion = if ($env:KODA_CLI_VERSION) { $env:KODA_CLI_VERSION } else { $env:OPENCODE_CLI_VERSION }
if ($cliVersion) {
    $env:KODA_CLI_VERSION = $cliVersion
    $env:OPENCODE_CLI_VERSION = $cliVersion
}
$bundleCli = if ($env:KODA_BUNDLE_CLI) { $env:KODA_BUNDLE_CLI } else { $env:OPENCODE_RUNE_BUNDLE_CLI }
$env:KODA_BUNDLE_CLI = $bundleCli
if ($bundleCli) { $env:OPENCODE_RUNE_BUNDLE_CLI = $bundleCli }
$symbolsFlag = if ($env:KODA_SYMBOLS) { $env:KODA_SYMBOLS } else { $env:OPENCODE_RUNE_SYMBOLS }
$pgoGenerate = if ($env:KODA_PGO_GENERATE) { $env:KODA_PGO_GENERATE } else { $env:OPENCODE_RUNE_PGO_GENERATE }
$oneFile = if ($env:KODA_ONE_FILE) { $env:KODA_ONE_FILE } else { $env:OPENCODE_RUNE_ONE_FILE }
$staleProfileOk = if ($env:KODA_STALE_PROFILE_OK) { $env:KODA_STALE_PROFILE_OK } else { $env:OPENCODE_RUNE_STALE_PROFILE_OK }
$env:KODA_SYMBOLS = $symbolsFlag
$env:KODA_PGO_GENERATE = $pgoGenerate
$env:KODA_ONE_FILE = $oneFile
$env:KODA_STALE_PROFILE_OK = $staleProfileOk
$skipCargoBuild = if ($env:KODA_SKIP_CARGO_BUILD) { $env:KODA_SKIP_CARGO_BUILD } else { $env:OPENCODE_RUNE_SKIP_CARGO_BUILD }
$env:KODA_SKIP_CARGO_BUILD = $skipCargoBuild
if ($skipCargoBuild) { $env:OPENCODE_RUNE_SKIP_CARGO_BUILD = $skipCargoBuild }
if ($symbolsFlag) { $env:OPENCODE_RUNE_SYMBOLS = $symbolsFlag }
if ($pgoGenerate) { $env:OPENCODE_RUNE_PGO_GENERATE = $pgoGenerate }
if ($oneFile) { $env:OPENCODE_RUNE_ONE_FILE = $oneFile }
if ($staleProfileOk) { $env:OPENCODE_RUNE_STALE_PROFILE_OK = $staleProfileOk }
if (-not $Payload -and $Profile -eq 'release' -and $bundleCli -eq '0') {
    throw 'Release packages must include koda-cli.exe. Remove OPENCODE_RUNE_BUNDLE_CLI=0 or use -Profile dev.'
}
if (-not $Payload -and $channel -eq 'local' -and $bundleCli -ne '0' -and -not $env:KODA_CLI_SOURCE -and -not $cliVersion) {
    throw 'Local packages must set KODA_CLI_VERSION (or KODA_CLI_SOURCE) so the bundled CLI cannot silently drift to the dev tag.'
}
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$hostArch = if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'arm64' } else { 'x64' }
if (-not $Arch) { $Arch = $hostArch }
$Arch = $Arch.ToLowerInvariant()
$cross = $Arch -ne $hostArch
$triple = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Arch]
if ($Profile -eq 'release') {
    $browserVersion = Get-BrowserVersion $root
    $engineTarget = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath((Join-Path $target 'koda-browser'))
    $browserArchive = Join-Path $engineTarget "package-$Arch/OpenCode-Browser-Engine-$browserVersion-windows-$Arch.tar.zst"
    $officeVersion = Get-OfficeVersion $root
    $officeTarget = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath((Join-Path $target 'koda-office'))
    $officeArchive = Join-Path $officeTarget "package-$Arch/OpenCode-Office-Engine-$officeVersion-windows-$Arch.tar.zst"
}
if ($cross) { $target = Join-Path $target $triple }
$bin = Join-Path $target ($(if ($Profile -eq 'release') { 'release' } else { 'debug' }))
$flags = @(if ($Profile -eq 'release') { '--release' }) + @(if ($cross) { '--target', $triple })
$stem = "Koda-$version-windows-$Arch"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path

function Invoke-Cargo([string[]] $Arguments) {
    $parts = $Cargo -split ' '
    & $parts[0] @($parts | Select-Object -Skip 1) @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed" }
}

function Assert-Payload([string] $Archive) {
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    $entries = @(& $tar -tf $Archive 2>$null)
    $code = $LASTEXITCODE
    if ($code -ne 0) { throw "could not inspect payload archive $Archive" }
    if ($bundleCli -ne '0' -and -not ($entries | Where-Object { "$_" -match '(^|[\\/])koda-cli\.exe$' })) {
        throw "payload archive $Archive does not contain koda-cli.exe. Build the install folder with KODA_BUNDLE_CLI=1 or set KODA_BUNDLE_CLI=0 explicitly."
    }
    if ($Profile -eq 'release') { Assert-EnginePayload $Archive $entries $Arch $browserVersion $officeVersion }
}

if ($Payload) {
    $embed = (Resolve-Path $Payload).Path
    Assert-Payload $embed
} else {
    # A release app is the shipped build: its profile-guided optimisation profile comes with it.
    if ($Profile -eq 'release') {
        # A pull request from a branch with "symbols" in its name (or KODA_SYMBOLS=1) builds
        # the shipped code with line tables and leaves its PDB in -Out, for profilers that name the
        # source (perf/README.md). Only the debug directory of the exe differs from a build without:
        # release.ps1 asks for the line tables, in a way that keeps every symbol's name.
        $symbols = $symbolsFlag -eq '1' -or $env:GITHUB_HEAD_REF -match 'symbols'
        # The shipped app is two files: a thin opencode-desktop.exe (apps/desktop-thin) that loads the
        # app from opencode-desktop.dll beside it (apps/desktop-library: the same code, allocator and
        # profile as the one-file exe). Windows Defender checks a new exe before its first process
        # exists at 30-36 ms per MiB of the exe, and does not check a library that way
        # (apps/desktop-thin/src/main.rs has the numbers). A build that records a profile
        # (release.ps1's `pgo-train/` branches) stays one file, as its training run drives it; so does a
        # pull request from a branch with "one-file" in its name (or KODA_ONE_FILE=1): the same
        # code in one exe, to time against.
        $thin = -not ($pgoGenerate -eq '1' -or $env:GITHUB_HEAD_REF -match '^pgo-train/' -or $oneFile -eq '1' -or $env:GITHUB_HEAD_REF -match 'one-file')
        if ($skipCargoBuild -eq '1') {
            $appBin = if ($cross) { $bin } else { Join-Path $target "$triple/release" }
            foreach ($archive in $browserArchive, $officeArchive) {
                if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) {
                    throw "KODA_SKIP_CARGO_BUILD=1 requires $archive from a full release package."
                }
            }
            $required = if ($thin) { @('opencode-desktop-thin.exe', 'opencode_desktop_app.dll') } else { @('opencode-desktop.exe') }
            foreach ($file in $required) {
                if (-not (Test-Path (Join-Path $appBin $file))) {
                    throw "KODA_SKIP_CARGO_BUILD=1 requested, but release output is missing $file in $appBin"
                }
            }
        } else {
            Build-BrowserArchive $root $engineTarget $Arch $Cargo
            Build-OfficeArchive $root $officeTarget $Arch $Cargo $officeVersion
            $oldPin = $env:KODA_BROWSER_BUNDLE
            $oldOfficePin = $env:KODA_OFFICE_BUNDLE
            try {
                $env:KODA_BROWSER_BUNDLE = Get-EnginePin browser $browserArchive $Arch $browserVersion
                $env:KODA_OFFICE_BUNDLE = Get-EnginePin office $officeArchive $Arch $officeVersion
                & (Join-Path $root 'apps/desktop/scripts/release.ps1') -Cargo $Cargo -Target $triple -Package $(if ($thin) { 'opencode-desktop-library' } else { 'opencode-desktop' })
                if ($LASTEXITCODE -ne 0) { throw 'the release build failed' }
            } finally {
                $env:KODA_BROWSER_BUNDLE = $oldPin
                $env:KODA_OFFICE_BUNDLE = $oldOfficePin
            }
            if ($thin) { Invoke-Cargo @('build', '--release', '-p', 'opencode-desktop-thin', '--target', $triple) }
        }
        # release.ps1 always names the target, so the app is under target/<triple>/ even when native.
        $appBin = if ($cross) { $bin } else { Join-Path $target "$triple/release" }
    } else {
        $thin = $false
        Invoke-Cargo (@('build', '-p', 'opencode-desktop') + $flags)
        $appBin = $bin
    }

    # Both updater archives and setup take the same desktop and engines.
    $stage = Join-Path $Out 'stage'
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    New-Item -ItemType Directory $stage | Out-Null
    $exe = Join-Path $stage 'koda.exe'
    if ($thin) {
        Copy-Item (Join-Path $appBin 'opencode-desktop-thin.exe') $exe
        Copy-Item (Join-Path $appBin 'opencode_desktop_app.dll') (Join-Path $stage 'koda.dll')
    } else {
        Copy-Item (Join-Path $appBin 'opencode-desktop.exe') $exe
    }
    if ($Profile -eq 'release') {
        Copy-Item -LiteralPath $browserArchive -Destination (Join-Path $stage 'koda-browser.tar.zst')
        Copy-Item -LiteralPath $officeArchive -Destination (Join-Path $stage 'koda-office.tar.zst')
        Assert-EnginePair browser $stage $Arch $browserVersion
        Assert-EnginePair office $stage $Arch $officeVersion
    }
    if (-not $cross) {
        $reported = (& $exe --version | Out-String).Trim()
        if ($reported -ne "koda $version ($channel)") { throw "koda --version reported '$reported', expected 'koda $version ($channel)'" }
    }
    if ($env:KODA_CLI_SOURCE) {
        $cliSource = (Resolve-Path $env:KODA_CLI_SOURCE).Path
        Copy-Item $cliSource (Join-Path $stage 'koda-cli.exe') -Force
        foreach ($native in @('process-lock-win32-x64.node', 'process-lock-manifest.json')) {
            $nativeSource = Join-Path (Split-Path $cliSource) $native
            if (Test-Path $nativeSource) { Copy-Item $nativeSource (Join-Path $stage $native) -Force }
        }
        # The service runtime has its own version. It may advance independently of the desktop
        # app, and the desktop uses this file to reject a service from another CLI release.
        $cliReported = (& $cliSource --version | Out-String).Trim()
        if (-not $cliReported) { throw "The bundled Koda service runtime did not report a version." }
        $cliVersion = if ($cliReported -match '\bv([0-9][0-9A-Za-z.+-]*)\b') { $Matches[1] } else { $cliReported }
        Set-Content (Join-Path $stage 'koda-cli.version') $cliVersion -NoNewline
    } elseif ($bundleCli -ne '0') {
        $js = if (Get-Command bun -ErrorAction SilentlyContinue) { 'bun' } elseif (Get-Command node -ErrorAction SilentlyContinue) { 'node' } else { throw 'Need bun or node on PATH to fetch the bundled Koda service runtime.' }
        & $js (Join-Path $root 'scripts/fetch-cli.mjs') --target "windows-$Arch" --dest $stage --channel $channel
        if ($LASTEXITCODE -ne 0) { throw 'fetching the bundled Koda service runtime failed' }
    }
    Copy-Item (Join-Path $root 'apps/desktop/assets/icon/koda-brand-icon.png') (Join-Path $stage 'notification-icon.png')
    Copy-Item (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE')
    Copy-Item (Join-Path $root 'THIRD_PARTY_NOTICES.md') (Join-Path $stage 'THIRD_PARTY_NOTICES.md')
    $zip = Join-Path $Out "$stem.zip"
    Remove-Item -Force $zip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    $tarZst = Join-Path $Out "$stem.tar.zst"
    Remove-Item -Force $tarZst -ErrorAction SilentlyContinue
    $entries = @(Get-ChildItem -LiteralPath $stage | Sort-Object Name | ForEach-Object Name)
    & "$env:SystemRoot\System32\tar.exe" --format paxr --zstd --options 'zstd:compression-level=19,zstd:threads=0' -cf $tarZst -C $stage -- @entries
    if ($LASTEXITCODE -ne 0) { throw "creating $tarZst failed" }
    $embed = $tarZst
    Remove-Item -Recurse -Force $stage
    # The PDB keeps the name its image looks for beside itself: the library's, which holds the app.
    if ($Profile -eq 'release' -and $symbols) { Copy-Item (Join-Path $appBin $(if ($thin) { 'opencode_desktop_app.pdb' } else { 'opencode_desktop.pdb' })) $Out }
}

$env:KODA_SETUP_PAYLOAD = $embed
$env:OPENCODE_RUNE_SETUP_PAYLOAD = $embed
try {
    Invoke-Cargo (@('build', '-p', 'opencode-rune-setup') + $flags)
} finally {
    Remove-Item Env:KODA_SETUP_PAYLOAD
    Remove-Item Env:OPENCODE_RUNE_SETUP_PAYLOAD
}
$setup = Join-Path $Out "$stem-setup.exe"
Copy-Item (Join-Path $bin 'opencode-rune-setup.exe') $setup -Force

foreach ($file in @(if (-not $Payload) { $zip, $tarZst }) + $setup) {
    $hash = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLowerInvariant()
    '{0}  {1}  {2:N0} bytes' -f $hash, (Split-Path -Leaf $file), (Get-Item $file).Length
}
