<#
.SYNOPSIS
Builds mochi.exe with UIAccess, signs it with a local test certificate and installs it where Windows allows UIAccess.

.DESCRIPTION
UIAccess lets a program receive keys typed into elevated windows and draw above them. Windows grants it only to a
binary signed by a certificate this machine trusts and started from a secure folder such as Program Files; an
unsigned UIAccess build refuses to start ("A referral was returned from the server").

This is the phase 0 experiment only: it trusts a self-signed certificate on this machine. Run it from an elevated
PowerShell. -Remove deletes the installed copy and the certificate again.

.EXAMPLE
scripts/uiaccess.ps1
Then, from a normal (not elevated) terminal:
& "$env:ProgramFiles\Mochi\mochi.exe" elevated --activate --watch-seconds 30

.EXAMPLE
scripts/uiaccess.ps1 -Remove
#>
param([switch]$Remove)

$ErrorActionPreference = 'Stop'
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this from an elevated PowerShell: it installs to Program Files and trusts a certificate.'
}

$root = Split-Path -Parent $PSScriptRoot
$installDir = Join-Path $env:ProgramFiles 'Mochi'
$installed = Join-Path $installDir 'mochi.exe'
$subject = 'CN=Mochi local UIAccess test'

if ($Remove) {
    Remove-Item $installDir -Recurse -Force -ErrorAction SilentlyContinue
    Get-ChildItem Cert:\LocalMachine\Root, Cert:\LocalMachine\My | Where-Object Subject -eq $subject | Remove-Item
    Write-Host "Removed $installDir and the '$subject' certificate."
    return
}

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { throw 'signtool.exe not found; install the Windows SDK.' }

$targetDir = Join-Path $root 'target\uiaccess'
$env:MOCHI_UIACCESS = '1'
try {
    cargo build --release --target-dir $targetDir --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Remove-Item Env:\MOCHI_UIACCESS
}

$cert = Get-ChildItem Cert:\LocalMachine\My | Where-Object Subject -eq $subject | Select-Object -First 1
if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject -CertStoreLocation Cert:\LocalMachine\My `
        -NotAfter (Get-Date).AddYears(1)
    $cer = Join-Path $env:TEMP 'mochi-uiaccess.cer'
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null
    Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Remove-Item $cer
}

New-Item -ItemType Directory -Force $installDir | Out-Null
Copy-Item (Join-Path $targetDir 'release\mochi.exe') $installed -Force
& $signtool.FullName sign /fd SHA256 /sm /s My /sha1 $cert.Thumbprint $installed
if ($LASTEXITCODE -ne 0) { throw 'signing failed' }

Write-Host "Installed $installed with UIAccess."
Write-Host "From a normal (not elevated) terminal, run:"
Write-Host "  & '$installed' elevated --activate --watch-seconds 30"
