# Build the companion in a dedicated, disposable checkout. Never point this
# at the desktop workspace or at a developer's server checkout.
param(
    [Parameter(Mandatory)][string] $Checkout,
    [string] $Bun = 'bun',
    [switch] $RefreshDisposable,
    [switch] $ExternalRipgrep
)
$ErrorActionPreference = 'Stop'
$rev = 'e78283a2217c8c7501c5b45a4687ab1781f8e8c2'
$version = '2.6.7-koda.13'
$Bun = (Get-Command $Bun -CommandType Application).Source
if ((& $Bun --version) -ne '1.4.4') { throw 'Use Bun 1.4.4' }
if (!(Test-Path -LiteralPath $Checkout)) {
    git clone --depth 1 --branch v2.6.7 --filter=blob:none --sparse --no-checkout https://github.com/anomalyco/opencode.git $Checkout
    if ($LASTEXITCODE) { throw 'Clone failed' }
    $packages = 'ai','cli','client','codemode','core','http-recorder','httpapi-codegen','latex','locale','merman','nav-menus','plugin','plugin-browser','process-daemon','protocol','schema','script','sdk','server','simulation','theme','tui','util'
    $sources = $packages | ForEach-Object { "/packages/$_/src/" }
    $sounds = 'bip-bop-01','bip-bop-03','staplebops-06','nope-03','yup-01' | ForEach-Object { "/packages/ui/src/assets/audio/$_.mp3" }
    git -C $Checkout sparse-checkout set --no-cone '/.github/TEAM_MEMBERS' '/script/native-arch.ts' @sources @sounds '/packages/ui/src/theme/' '/packages/*/script/' '/packages/**/package.json' '/packages/*/tsconfig*.json' '/services/**/package.json' '/patches/' '/package.json' '/bun.lock' '/bunfig.toml' '/tsconfig.json'
    if ($LASTEXITCODE) { throw 'Sparse checkout failed' }
    git -C $Checkout checkout --detach $rev
    if ($LASTEXITCODE) { throw 'Checkout failed' }
}
if ((git -C $Checkout rev-parse HEAD) -ne $rev) { throw 'Unexpected CLI revision' }
$Checkout = (Resolve-Path -LiteralPath $Checkout).Path
$options = @()
if ($RefreshDisposable) { $options += '--refresh-disposable' }
node "$PSScriptRoot/overlay.mjs" $Checkout @options
if ($LASTEXITCODE) { throw 'Companion overlay failed' }
$ultraSource = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'koda-ultra.ts') -Raw
if ($ultraSource -notmatch 'const archived = true' -or $ultraSource -notmatch 'const enabled = !archived &&') {
    throw 'Ultra archive gate is missing; refusing to build the companion CLI'
}
$oldPath, $oldChannel, $oldVersion, $oldTarget = $env:PATH, $env:OPENCODE_CHANNEL, $env:OPENCODE_VERSION, $env:OPENCODE_TARGET
try {
    $env:PATH = "$(Split-Path $Bun);$env:PATH"
    # This channel retains the original service.json and database names.
    $env:OPENCODE_CHANNEL = 'latest'
    $env:OPENCODE_VERSION = $version
    $env:OPENCODE_TARGET = 'windows-x64'
    & $Bun install --cwd $Checkout --frozen-lockfile --ignore-scripts --filter opencode --filter '@opencode/cli' --filter '@opencode/core' --filter '@opencode/script'
    if ($LASTEXITCODE) { throw 'Dependency install failed' }
    $cli = Join-Path $Checkout 'packages/cli'
    $argsBuild = @('--single', '--skip-install', '--skip-web-ui', '--outdir=dist-koda')
    if ($ExternalRipgrep) { $argsBuild += '--skip-ripgrep' }
    & $Bun "$cli/script/build.ts" @argsBuild
    if ($LASTEXITCODE) { throw 'Companion build failed' }
    $exe = Join-Path $cli 'dist-koda/cli-windows-x64/bin/opencode.exe'
    if ((& $exe --version) -ne "opencode v$version") { throw 'CLI version mismatch' }
    Write-Host "KODA_CLI_SOURCE=$exe"
    Get-FileHash $exe -Algorithm SHA256
} finally {
    $env:PATH, $env:OPENCODE_CHANNEL, $env:OPENCODE_VERSION, $env:OPENCODE_TARGET = $oldPath, $oldChannel, $oldVersion, $oldTarget
}
