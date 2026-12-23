<#
.SYNOPSIS
Builds a release of Mochi Shell and the signed update manifest for GitHub Releases.

.DESCRIPTION
Builds mochi.exe in release mode and copies it to dist\v<version>\MochiShellSetup.exe. It also writes
mochi-update.txt next to it (version, download address, size, SHA-256, notes) and signs that file with the
update key in %USERPROFILE%\.mochi-release (run `mochi release keygen` once first) or, on GitHub, in the
environment variable MOCHI_UPDATE_KEY, writing
mochi-update.txt.sig. Upload all three files to a GitHub release tagged v<version>; Mochi reads the manifest of
the latest release.

With -Certificate, the setup also carries Mochi's identity package, which gives the installed mochi.exe package
identity (Pings needs it to read notifications): the build takes the certificate's subject as the package's
publisher, `mochi identity pack` writes the package, signtool signs it with the certificate, and a second build
embeds the signed package, which the installer registers. Without -Certificate the release has no identity
package.

.PARAMETER Version
The version of an already built mochi.exe, with -NoBuild; otherwise it is the one in Cargo.toml. CI passes what
scripts/version.ps1 chose.

.PARAMETER Certificate
Thumbprint of a code signing certificate with its private key in Cert:\CurrentUser\My.

.PARAMETER TimestampUrl
An RFC 3161 time stamp server for the package signature, e.g. http://timestamp.digicert.com.

.EXAMPLE
scripts/release.ps1 -Notes "Pocket and Puff."

.EXAMPLE
scripts/release.ps1 -Notes "Pings." -Certificate 0123456789ABCDEF0123456789ABCDEF01234567 -TimestampUrl http://timestamp.digicert.com
#>
param(
    [string]$Notes = '',
    [switch]$NoBuild,
    [string]$Version = '',
    [string]$Certificate = '',
    [string]$TimestampUrl = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if ($Version) {
    if (-not $NoBuild) { throw '-Version names a finished build: add -NoBuild' }
} else {
    $cargo = Get-Content (Join-Path $root 'Cargo.toml') -Raw
    if ($cargo -notmatch '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') { throw 'no version in Cargo.toml' }
    $Version = $Matches[1]
}
$exe = Join-Path $root 'target\release\mochi.exe'

function Build-Release {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
}

# The signtool of the newest Windows SDK, or the one on PATH.
function Find-SignTool {
    $onPath = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem -Path (Join-Path $kits '*\x64\signtool.exe') -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
        Select-Object -First 1
    if (-not $found) { throw "signtool.exe is not on PATH or in $kits; install the Windows SDK" }
    return $found.FullName
}

# The build reads these; keep the caller's values and put them back at the end.
$savedPublisher = $env:MOCHI_IDENTITY_PUBLISHER
$savedPackage = $env:MOCHI_IDENTITY_PACKAGE
try {
    $env:MOCHI_IDENTITY_PACKAGE = $null
    if ($Certificate) {
        if ($NoBuild) { throw '-Certificate needs to build: leave out -NoBuild' }
        $thumbprint = ($Certificate -replace '\s', '').ToUpperInvariant()
        $cert = Get-Item -Path "Cert:\CurrentUser\My\$thumbprint" -ErrorAction SilentlyContinue
        if (-not $cert) { throw "no certificate $thumbprint in Cert:\CurrentUser\My" }
        if (-not $cert.HasPrivateKey) { throw "the certificate $thumbprint has no private key here" }
        $env:MOCHI_IDENTITY_PUBLISHER = $cert.Subject
        Build-Release

        $packageDir = Join-Path $root 'target\identity'
        New-Item -ItemType Directory -Force -Path $packageDir | Out-Null
        $package = Join-Path $packageDir 'MochiShell.Identity.msix'
        Remove-Item $package -Force -ErrorAction SilentlyContinue
        # mochi.exe is a windowed program: piping its output makes PowerShell wait for it.
        $packed = & $exe identity pack $package 2>&1 | Out-String
        if (-not (Test-Path $package)) { throw "packing the identity package failed: $packed" }

        $signArgs = @('sign', '/fd', 'SHA256', '/sha1', $thumbprint, '/s', 'My')
        if ($TimestampUrl) { $signArgs += @('/tr', $TimestampUrl, '/td', 'SHA256') }
        & (Find-SignTool) @signArgs $package
        if ($LASTEXITCODE -ne 0) { throw 'signing the identity package failed' }

        $env:MOCHI_IDENTITY_PACKAGE = $package
        Build-Release
        Write-Host "Identity package for $($cert.Subject) signed and embedded."
    } else {
        Write-Warning 'No -Certificate: this release carries no identity package, so Pings cannot read notifications where Windows requires package identity.'
        $env:MOCHI_IDENTITY_PUBLISHER = $null
        if (-not $NoBuild) { Build-Release }
    }
} finally {
    $env:MOCHI_IDENTITY_PUBLISHER = $savedPublisher
    $env:MOCHI_IDENTITY_PACKAGE = $savedPackage
}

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
