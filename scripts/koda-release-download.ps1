# Fetch only the inputs needed for Windows signing, after verifying the release tag.
param(
    [Parameter(Mandatory)] [ValidatePattern('^2\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$')] [string] $Version,
    [Parameter(Mandatory)] [ValidatePattern('^[0-9a-f]{40}$')] [string] $Commit,
    [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'
$repo = 'zh2100/koda-opencode'
$tag = "koda-v$Version"
$actual = gh api "repos/$repo/commits/$tag" --jq .sha
if ($LASTEXITCODE -or $actual -cne $Commit) { throw "Unexpected $tag commit: $actual" }
$release = gh api "repos/$repo/releases/tags/$tag" | ConvertFrom-Json
if ($LASTEXITCODE -or $release.draft -or $release.prerelease -or $release.tag_name -cne $tag) {
    throw "Missing public stable release $tag"
}
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$names = @('SHA256SUMS.txt')
foreach ($arch in 'x64','arm64') {
    $stem = "Koda-$Version-windows-$arch"
    $names += "$stem.tar.zst", "$stem-setup.exe"
}
foreach ($name in $names) {
    $asset = @($release.assets | Where-Object name -CEQ $name)
    if ($asset.Count -ne 1 -or $asset[0].state -ne 'uploaded' -or $asset[0].digest -cnotmatch '^sha256:[a-f0-9]{64}$') {
        throw "Missing or invalid release asset: $name"
    }
    $path = Join-Path $Out $name
    if (-not (Test-Path -LiteralPath $path)) {
        gh release download $tag --repo $repo --pattern $name --output "$path.part" --clobber
        if ($LASTEXITCODE) { throw "Unable to download $name" }
        Move-Item -LiteralPath "$path.part" -Destination $path
    }
    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-Item -LiteralPath $path).Length -ne $asset[0].size -or "sha256:$hash" -cne $asset[0].digest) {
        throw "GitHub size or digest mismatch for $path; inspect and remove the file before retrying."
    }
    Write-Host "$hash  $name"
}
$sums = Get-Content -LiteralPath (Join-Path $Out 'SHA256SUMS.txt')
foreach ($asset in $release.assets) {
    if ($asset.name -ceq 'SHA256SUMS.txt') { continue }
    $hash = $asset.digest -replace '^sha256:', ''
    if ($sums -cnotcontains "$hash  $($asset.name)") { throw "Checksum list mismatch: $($asset.name)" }
}
Write-Host "Verified $tag ($Commit) against $($release.html_url)"
