param(
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\EdgeTap",
    [switch]$KeepSettings
)

$ErrorActionPreference = 'Stop'

# Stop any running EdgeTap / ptp_probe instance cleanly before removing binaries.
foreach ($proc in @('edgetap', 'ptp_probe')) {
    Get-Process -Name $proc -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 350

# Remove ONLY EdgeTap's own per-user Run, Uninstall, and optional Software\EdgeTap entries.
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Get-ItemProperty -Path $runKey -Name 'EdgeTap' -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $runKey -Name 'EdgeTap'
    Write-Host "Removed HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap"
}
foreach ($key in @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\EdgeTap',
    'HKCU:\Software\EdgeTap'
)) {
    if (Test-Path $key) {
        Remove-Item -Recurse -Force $key
        Write-Host "Removed $key"
    }
}
$desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'EdgeTap.lnk'
if (Test-Path $desktopLnk) { Remove-Item -Force $desktopLnk }
$startFolder = Join-Path ([Environment]::GetFolderPath('Programs')) 'EdgeTap'
if (Test-Path $startFolder) { Remove-Item -Recurse -Force $startFolder }

if (Test-Path $InstallDir) {
    Remove-Item -Recurse -Force $InstallDir
    Write-Host "Removed install directory: $InstallDir"
}

if (-not $KeepSettings) {
    foreach ($dataDir in @((Join-Path $env:LOCALAPPDATA 'EdgeTap'), (Join-Path $env:APPDATA 'EdgeTap'))) {
        if (Test-Path $dataDir) {
            Remove-Item -Recurse -Force $dataDir
            Write-Host "Removed user settings/logs: $dataDir"
        }
    }
} else {
    Write-Host "Preserved user settings/logs (-KeepSettings specified)."
}
