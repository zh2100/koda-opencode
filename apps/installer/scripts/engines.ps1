# Both preview engines and the desktop form one release. Read the same version
# inputs as their packagers, including when reusing binaries or a signed payload.
function Get-BrowserVersion([string] $Root) {
    $installer = Get-Content -Raw -LiteralPath (Join-Path $Root 'crates/browser-pane/src/installer.rs')
    $lock = Get-Content -Raw -LiteralPath (Join-Path $Root 'apps/browser-engine/Cargo.lock')
    $revision = [regex]::Match($installer, 'pub const ENGINE_REVISION: u32 = (\d+);').Groups[1].Value
    $cef = [regex]::Match($lock, 'name = "cef-dll-sys"\r?\nversion = "[^"]+\+(\d+\.\d+\.\d+)"').Groups[1].Value
    if (-not $revision -or -not $cef) { throw 'Cannot determine the browser engine revision and CEF version.' }
    return "$cef.$revision"
}

function Get-OfficeVersion([string] $Root) {
    $installer = Get-Content -Raw -LiteralPath (Join-Path $Root 'features/office/src/engine/installer.rs')
    $lock = Get-Content -Raw -LiteralPath (Join-Path $Root 'apps/office-engine/Cargo.lock')
    $revision = [regex]::Match($installer, 'pub const OFFICE_ENGINE_REVISION: u32 = (\d+);').Groups[1].Value
    $betterOffice = [regex]::Match($lock, 'name = "betteroffice-opc"\r?\nversion = "(\d+\.\d+\.\d+)"').Groups[1].Value
    if (-not $revision -or -not $betterOffice) { throw 'Cannot determine the Office engine revision and BetterOffice version.' }
    return "$betterOffice.$revision"
}

function Get-EnginePin([string] $Kind, [string] $Archive, [string] $Arch, [string] $Version) {
    if (-not (Test-Path -LiteralPath $Archive -PathType Leaf)) {
        throw "Missing $Kind engine: $Archive. Run a full release package without KODA_SKIP_CARGO_BUILD."
    }
    $size = (Get-Item -LiteralPath $Archive).Length
    if ($size -le 0 -or ($Kind -eq 'office' -and $size -gt 512MB)) { throw "Invalid $Kind engine size: $Archive" }
    $hash = (Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
    return "koda-${Kind}-v1:windows-${Arch}:${Version}:${size}:$hash"
}

function Build-BrowserArchive([string] $Root, [string] $TargetDir, [string] $Arch, [string] $Cargo) {
    $outDir = Join-Path $TargetDir "package-$Arch"
    $oldCef = $env:CEF_PATH
    try {
        & (Join-Path $Root 'apps/browser-engine/scripts/package-windows.ps1') `
            -Arch $Arch -Component Combined -Out $outDir -TargetDir $TargetDir -Cargo $Cargo
        if ($LASTEXITCODE -ne 0) { throw 'Browser engine packaging failed.' }
    } finally {
        $env:CEF_PATH = $oldCef
    }
    # The bootstrap loads the sandboxed client DLL. Catch loader/signing failures
    # on the native target before spending time building the desktop.
    if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq $Arch) {
        $bootstrap = Join-Path $outDir "stage-$Arch/OpenCode Browser Engine/opencode-browser-engine.exe"
        $start = [Diagnostics.ProcessStartInfo]::new($bootstrap, '--print-cef-dir')
        $start.UseShellExecute = $false
        $process = [Diagnostics.Process]::Start($start)
        try {
            if (-not $process.WaitForExit(60000)) {
                $process.Kill()
                throw 'Browser bootstrap did not exit within 60 seconds.'
            }
            if ($process.ExitCode -ne 0) { throw "Browser bootstrap failed (exit $($process.ExitCode))." }
        } finally {
            $process.Dispose()
        }
    }
}

function Build-OfficeArchive([string] $Root, [string] $TargetDir, [string] $Arch, [string] $Cargo, [string] $Version) {
    $outDir = Join-Path $TargetDir "package-$Arch"
    & (Join-Path $Root 'apps/office-engine/scripts/package-windows.ps1') `
        -Arch $Arch -Out $outDir -TargetDir $TargetDir -Cargo $Cargo
    if ($LASTEXITCODE -ne 0) { throw 'Office engine packaging failed.' }
    if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq $Arch) {
        $engine = Join-Path $outDir "stage-$Arch/OpenCode Office Engine/opencode-office-engine.exe"
        $protocol = Get-Content -Raw -LiteralPath (Join-Path $Root 'crates/office-protocol/src/lib.rs')
        $wire = [regex]::Match($protocol, 'pub const PROTOCOL_VERSION: u32 = (\d+);').Groups[1].Value
        $reported = (& $engine --version | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or -not $wire -or $reported -ne "opencode-office-engine $Version (protocol v$wire)") {
            throw "Office engine version check failed: '$reported'"
        }
    }
}

# Never run a supplied payload to verify it. Check the exact ASCII option_env! value
# in the desktop image; this also works on a cross-build and after Authenticode signing.
function Assert-EnginePair([string] $Kind, [string] $Folder, [string] $Arch, [string] $Version) {
    $pin = Get-EnginePin $Kind (Join-Path $Folder "koda-$Kind.tar.zst") $Arch $Version
    $image = Join-Path $Folder 'koda.dll'
    if (-not (Test-Path -LiteralPath $image -PathType Leaf)) { $image = Join-Path $Folder 'koda.exe' }
    $reader = [IO.StreamReader]::new($image, [Text.Encoding]::ASCII, $false)
    try {
        $buffer = [char[]]::new(1MB)
        $tail = ''
        while (($count = $reader.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $chunk = $tail + [string]::new($buffer, 0, $count)
            if ($chunk.Contains($pin)) { return }
            $tail = $chunk.Substring([Math]::Max(0, $chunk.Length - $pin.Length + 1))
        }
    } finally {
        $reader.Dispose()
    }
    throw "Desktop and $Kind engine do not match ($Arch, $Version). Rebuild the full release without KODA_SKIP_CARGO_BUILD."
}

function Assert-EnginePayload([string] $Archive, [string[]] $Entries, [string] $Arch, [string] $BrowserVersion, [string] $OfficeVersion) {
    $apps = @($Entries | Where-Object { $_ -match '^(?:\./)?(?:[^/\\]+/)?koda\.exe$' })
    if ($apps.Count -ne 1) { throw "Expected one koda.exe in $Archive" }
    $prefix = $apps[0] -replace 'koda\.exe$', ''
    if ($prefix -match '(^|/)\.\./|[:*?\[\]]') { throw "Invalid payload folder in $Archive" }
    $browser = "${prefix}koda-browser.tar.zst"
    $office = "${prefix}koda-office.tar.zst"
    if ($Entries -notcontains $browser) { throw "payload archive $Archive does not contain koda-browser.tar.zst beside koda.exe" }
    if ($Entries -notcontains $office) { throw "payload archive $Archive does not contain koda-office.tar.zst beside koda.exe" }
    $image = if ($Entries -contains "${prefix}koda.dll") { "${prefix}koda.dll" } else { $apps[0] }
    $temp = Join-Path ([IO.Path]::GetTempPath()) (New-Guid).ToString()
    New-Item -ItemType Directory -Path $temp | Out-Null
    try {
        & "$env:SystemRoot\System32\tar.exe" -xf $Archive -C $temp -- $image $browser $office
        if ($LASTEXITCODE -ne 0) { throw "Cannot inspect engines in $Archive" }
        $folder = if ($prefix) { Join-Path $temp $prefix } else { $temp }
        Assert-EnginePair browser $folder $Arch $BrowserVersion
        Assert-EnginePair office $folder $Arch $OfficeVersion
    } finally {
        Remove-Item -LiteralPath $temp -Force -Recurse
    }
}
