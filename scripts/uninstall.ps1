param(
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\EdgeTap",
    [switch]$DeleteSettings
)

$ErrorActionPreference = 'Stop'

# Stop any running EdgeTap instance cleanly before removing binaries.
Get-Process -Name 'edgetap' -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

# Remove ONLY EdgeTap's own per-user Run entry.
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Get-ItemProperty -Path $runKey -Name 'EdgeTap' -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $runKey -Name 'EdgeTap'
    Write-Host "Removed HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EdgeTap"
}

if (Test-Path $InstallDir) {
    Remove-Item -Recurse -Force $InstallDir
    Write-Host "Removed install directory: $InstallDir"
}

$dataDir = Join-Path $env:LOCALAPPDATA 'EdgeTap'
if ($DeleteSettings -and (Test-Path $dataDir)) {
    Remove-Item -Recurse -Force $dataDir
    Write-Host "Removed user settings/logs: $dataDir"
} else {
    Write-Host "Preserved user settings/logs under $dataDir (pass -DeleteSettings to remove)."
}
