param(
    [string]$Version = '0.14.0',
    [string]$TargetDir = 'target\x86_64-pc-windows-msvc\release'
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$AssetsDir = Join-Path $Root 'dist\release-assets'
$Stage = Join-Path $AssetsDir "edgetap-$Version-x86_64-pc-windows-msvc"
$ZipPath = Join-Path $AssetsDir "edgetap-$Version-x86_64-pc-windows-msvc.zip"

if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

Copy-Item -Force (Join-Path $Root "$TargetDir\Setup.exe") $Stage
Copy-Item -Force (Join-Path $Root "$TargetDir\edgetap.exe") $Stage
Copy-Item -Force (Join-Path $Root "$TargetDir\ptp_probe.exe") $Stage
Copy-Item -Force (Join-Path $Root 'config\default.toml') $Stage
Copy-Item -Force (Join-Path $Root 'README.md') $Stage
Copy-Item -Force (Join-Path $Root 'LICENSE') $Stage
Copy-Item -Force (Join-Path $Root 'THIRD_PARTY_NOTICES.md') $Stage
Copy-Item -Force (Join-Path $Root 'scripts\install.ps1') $Stage
Copy-Item -Force (Join-Path $Root 'scripts\uninstall.ps1') $Stage

$DocsStage = Join-Path $Stage 'docs'
New-Item -ItemType Directory -Force -Path $DocsStage | Out-Null
Copy-Item -Force (Join-Path $Root 'docs\*.md') $DocsStage

# Compute SHA-256 checksums for all binaries and docs inside stage.
$checksumLines = @()
Get-ChildItem -Path $Stage -File | Sort-Object Name | ForEach-Object {
    $hash = (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $checksumLines += "$hash  $($_.Name)"
}
Set-Content -Path (Join-Path $Stage 'checksums.txt') -Value ($checksumLines -join "`r`n") -Encoding ASCII

Compress-Archive -Path "$Stage\*" -DestinationPath $ZipPath -Force
$zipHash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content -Path "$ZipPath.sha256" -Value "$zipHash  $(Split-Path -Leaf $ZipPath)" -Encoding ASCII

Write-Host "Packaged: $ZipPath ($((Get-Item $ZipPath).Length) bytes)"
Write-Host "SHA-256:  $zipHash"
