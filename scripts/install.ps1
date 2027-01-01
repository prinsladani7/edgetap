param(
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\EdgeTap",
    [switch]$EnableAutostart
)

$ErrorActionPreference = 'Stop'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$SourceDir = Split-Path -Parent $ScriptDir

if (-not (Test-Path (Join-Path $SourceDir 'edgetap.exe'))) {
    $SourceDir = $ScriptDir
}
if (-not (Test-Path (Join-Path $SourceDir 'edgetap.exe'))) {
    throw "Could not find edgetap.exe in $SourceDir. Extract the portable ZIP first."
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Force (Join-Path $SourceDir 'edgetap.exe') $InstallDir
if (Test-Path (Join-Path $SourceDir 'ptp_probe.exe')) {
    Copy-Item -Force (Join-Path $SourceDir 'ptp_probe.exe') $InstallDir
}
if (Test-Path (Join-Path $SourceDir 'default.toml')) {
    Copy-Item -Force (Join-Path $SourceDir 'default.toml') $InstallDir
}
foreach ($doc in @('README.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md')) {
    $p = Join-Path $SourceDir $doc
    if (Test-Path $p) { Copy-Item -Force $p $InstallDir }
}

if ($EnableAutostart) {
    $exe = Join-Path $InstallDir 'edgetap.exe'
    Set-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'EdgeTap' -Value "`"$exe`" --background"
    Write-Host "Enabled per-user autostart: HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap"
}

Write-Host "Installed EdgeTap to $InstallDir (user config preserved under $env:LOCALAPPDATA\EdgeTap)."
