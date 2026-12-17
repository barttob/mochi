<#
.SYNOPSIS
Builds a release of Mochi Shell and the signed update manifest for GitHub Releases.

.DESCRIPTION
Builds mochi.exe in release mode and copies it to dist\v<version>\MochiShellSetup.exe. It also writes
mochi-update.txt next to it (version, download address, size, SHA-256, notes) and signs that file with the
update key in %USERPROFILE%\.mochi-release (run `mochi release keygen` once first), writing
mochi-update.txt.sig. Upload all three files to a GitHub release tagged v<version>; Mochi reads the manifest of
the latest release.

.EXAMPLE
scripts/release.ps1 -Notes "Pocket and Puff."
#>
param(
    [string]$Notes = '',
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$cargo = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($cargo -notmatch '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') { throw 'no version in Cargo.toml' }
$version = $Matches[1]

if (-not $NoBuild) {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
}
$exe = Join-Path $root 'target\release\mochi.exe'
$dist = Join-Path $root "dist\v$version"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$setup = Join-Path $dist 'MochiShellSetup.exe'
Copy-Item $exe $setup -Force

$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLowerInvariant()
$size = (Get-Item $setup).Length
$oneLine = ($Notes -replace '[\r\n]+', ' ').Trim()
$manifest = Join-Path $dist 'mochi-update.txt'
$lines = @(
    "version=$version",
    "url=https://github.com/barttob/mochi/releases/download/v$version/MochiShellSetup.exe",
    "size=$size",
    "sha256=$hash",
    "notes=$oneLine"
)
# UTF-8 without a byte order mark, one line per key: the signature covers these exact bytes.
[System.IO.File]::WriteAllText($manifest, (($lines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding $false))

# mochi.exe is a windowed program: piping its output makes PowerShell wait for it.
$signed = & $exe release sign $manifest 2>&1 | Out-String
if (-not (Test-Path "$manifest.sig")) { throw "signing failed: $signed" }

Write-Host "Release v$version in $dist"
Write-Host "  MochiShellSetup.exe  $size bytes  sha256 $hash"
Write-Host "  mochi-update.txt, mochi-update.txt.sig"
Write-Host ''
Write-Host 'Publish with:'
Write-Host "  gh release create v$version `"$setup`" `"$manifest`" `"$manifest.sig`" --title `"Mochi Shell $version`" --notes `"$oneLine`""
