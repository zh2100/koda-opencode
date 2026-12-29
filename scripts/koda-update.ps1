# Sign Koda's Windows release index. The private key never leaves Windows CNG.
param(
    [Parameter(Mandatory)] [ValidatePattern('^2\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$')] [string] $Version,
    [string] $Artifacts,
    [string] $Output,
    [switch] $Initialize
)
$ErrorActionPreference = 'Stop'
if (!$Output) { $Output = Join-Path $PSScriptRoot '../updates/koda/desktop/stable.json' }
$name = 'Koda-Rune-v2-update'
$pin = Join-Path $PSScriptRoot '../features/updater/src/windows/release-key.hex'
function Hex([byte[]] $Data) { [BitConverter]::ToString($Data).Replace('-', '').ToLowerInvariant() }
function WriteUtf8($Path, $Text) {
    $full = [IO.Path]::GetFullPath($Path)
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($full)) | Out-Null
    [IO.File]::WriteAllText($full, $Text + "`n", [Text.UTF8Encoding]::new($false))
}
function Confirm-UpdateKey($Path, $PublicKey) {
    # A release built before the updater was added (or with another pin) would strand clients.
    $reader = [IO.StreamReader]::new($Path, [Text.Encoding]::ASCII, $false)
    try {
        $buffer = [char[]]::new(1MB)
        $tail = ''
        while (($count = $reader.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $chunk = $tail + [string]::new($buffer, 0, $count)
            if ($chunk.Contains($PublicKey)) { return }
            $tail = $chunk.Substring([Math]::Max(0, $chunk.Length - $PublicKey.Length + 1))
        }
        throw "Koda update public key not found in $Path"
    } finally { $reader.Dispose() }
}
if ($Initialize) {
    if ((Test-Path $pin) -or (Test-Path $Output) -or $Artifacts) { throw 'Initialization requires a new key pin and an empty feed.' }
    if (-not [Security.Cryptography.CngKey]::Exists($name)) {
        $options = [Security.Cryptography.CngKeyCreationParameters]::new()
        $options.ExportPolicy = [Security.Cryptography.CngExportPolicies]::AllowExport
        [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, $name, $options).Dispose()
    }
} elseif (-not $Artifacts) { throw 'Specify the folder with the release archives using -Artifacts.' }
$key = [Security.Cryptography.CngKey]::Open($name)
$signer = [Security.Cryptography.ECDsaCng]::new($key)
try {
    $blob = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    $public = '04' + (Hex $blob[8..71])
    if ($Initialize) { WriteUtf8 $pin $public }
    if ((Get-Content -Raw $pin).Trim() -cne $public) { throw 'Signing key does not match the public key in Koda.' }
    $targets = [ordered]@{}
    $base = "https://github.com/zh2100/koda-opencode/releases/download/koda-v$Version"
    foreach ($arch in 'x64','arm64') {
        if ($Initialize) { break }
        $stem = "Koda-$Version-windows-$arch"
        $archive = Join-Path $Artifacts "$stem.tar.zst"
        if (-not (Test-Path -LiteralPath $archive -PathType Leaf)) { continue }
        if (-not (Test-Path -LiteralPath (Join-Path $Artifacts "$stem-setup.exe") -PathType Leaf)) { throw "Missing setup for $arch" }
        $files = [ordered]@{}
        $temp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
        New-Item -ItemType Directory $temp | Out-Null
        try {
            & "$env:SystemRoot/System32/tar.exe" -xf $archive -C $temp
            if ($LASTEXITCODE) { throw "Cannot unpack $archive" }
            foreach ($item in Get-ChildItem -Force -LiteralPath $temp) {
                if ($item.PSIsContainer -or $item.Name -eq 'install.json' -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Unexpected entry: $item" }
                $files[$item.Name] = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
            }
            foreach ($file in 'koda.exe','koda.dll','koda-cli.exe','koda-cli.version','koda-browser.tar.zst','koda-office.tar.zst') {
                if (-not $files.Contains($file)) { throw "Missing $file in $archive" }
            }
            Confirm-UpdateKey (Join-Path $temp 'koda.dll') $public
            foreach ($binary in 'koda.exe','koda.dll') {
                $reader = [IO.BinaryReader]::new([IO.File]::OpenRead((Join-Path $temp $binary)))
                try {
                    $reader.BaseStream.Position = 60
                    $reader.BaseStream.Position = $reader.ReadUInt32() + 4
                    $machine = $reader.ReadUInt16()
                    if ($machine -ne @{ x64 = 0x8664; arm64 = 0xaa64 }[$arch]) { throw "Wrong architecture for $binary" }
                } finally { $reader.Dispose() }
            }
            if ($arch -eq 'x64' -or $env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {
                $reported = (& (Join-Path $temp 'koda.exe') --version | Out-String).Trim()
                if ($reported -cne "koda $Version (local)") { throw "Unexpected build identity: $reported" }
            }
        } finally { Remove-Item -LiteralPath $temp -Recurse -Force }
        $targets["windows-$arch-zst"] = [ordered]@{
            url = "$base/$stem.tar.zst"; size = (Get-Item $archive).Length
            sha256 = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant(); files = $files
        }
    }
    if (-not $Initialize -and !$targets.Count) { throw 'No Windows release archive found.' }
    $payload = [ordered]@{
        schema = 1; app = 'koda'; artifact = 'desktop'; channel = 'stable'; sequence = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        release = [ordered]@{ version = $Version; rollout_percent = 100; targets = $targets }
    } | ConvertTo-Json -Depth 10 -Compress
    $data = [Text.Encoding]::UTF8.GetBytes($payload)
    $digest = [Security.Cryptography.SHA256]::Create().ComputeHash($data)
    $sig = $signer.SignHash($digest)
    if (-not $signer.VerifyHash($digest, $sig)) { throw 'Signature verification failed' }
    $envelope = [ordered]@{ payload = $payload; signature = Hex $sig } | ConvertTo-Json -Compress
    if ([Text.Encoding]::UTF8.GetByteCount($envelope) + 2 -gt 12KB) { throw 'Release manifest exceeds the Windows helper limit.' }
    WriteUtf8 $Output $envelope
    Write-Host "Signed $Output for $Version ($($targets.Count) targets)"
} finally { $signer.Dispose(); $key.Dispose() }
