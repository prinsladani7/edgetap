param(
    [string]$Version = '0.27.1',
    [string]$TargetDir = 'target\x86_64-pc-windows-msvc\release'
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$AssetsDir = Join-Path $Root 'dist\release-assets'
$Stage = Join-Path $AssetsDir "edgetap-$Version-x86_64-pc-windows-msvc"
$OutExe = Join-Path $Root 'dist\EdgeTap.exe'
$LegacyRootExe = Join-Path $Root 'dist\EdgeTap-Setup.exe'
$HashFile = Join-Path $AssetsDir 'EdgeTap.exe.sha256'
$CompatExe = Join-Path $AssetsDir 'EdgeTap-Setup.exe'
$CompatHashFile = Join-Path $AssetsDir 'EdgeTap-Setup.exe.sha256'
$StubExe = Join-Path $Root "$TargetDir\Setup.exe"

if (-not (Test-Path $StubExe)) { throw "Missing $StubExe. Build release binaries first." }
if (-not (Test-Path $Stage)) { throw "Missing stage folder $Stage. Run package.ps1 first." }

# Collect payload entries cleanly (exclude Setup.exe itself so overlay never nests).
$files = @()
foreach ($name in @('edgetap.exe', 'ptp_probe.exe', 'default.toml', 'README.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'checksums.txt')) {
    $p = Join-Path $Stage $name
    if (Test-Path $p) { $files += @{ Rel = $name; Full = $p } }
}
$docsDir = Join-Path $Stage 'docs'
if (Test-Path $docsDir) {
    Get-ChildItem -Path $docsDir -File | Sort-Object Name | ForEach-Object {
        $files += @{ Rel = "docs/$($_.Name)"; Full = $_.FullName }
    }
}

# Build payload stream + manifest string in memory (~1.6 MB total).
$payloadMs = New-Object System.IO.MemoryStream
$manifestLines = @()
foreach ($entry in $files) {
    $bytes = [System.IO.File]::ReadAllBytes($entry.Full)
    $off = $payloadMs.Position
    $payloadMs.Write($bytes, 0, $bytes.Length)
    $manifestLines += "$off|$($bytes.Length)|$($entry.Rel)"
}
$manifestBytes = [System.Text.Encoding]::UTF8.GetBytes(($manifestLines -join "`n") + "`n")
$payloadBytes = $payloadMs.ToArray()
$payloadMs.Dispose()

# Concatenate payload + manifest and compute IEEE CRC-32 using fast inline C# helper.
$body = New-Object byte[] ($payloadBytes.Length + $manifestBytes.Length)
[System.Buffer]::BlockCopy($payloadBytes, 0, $body, 0, $payloadBytes.Length)
[System.Buffer]::BlockCopy($manifestBytes, 0, $body, $payloadBytes.Length, $manifestBytes.Length)

if (-not ('EdgeTapBuild.Crc32Helper' -as [type])) {
    Add-Type -MemberDefinition @'
public static uint Compute(byte[] data) {
    uint crc = 0xFFFFFFFFu;
    for (int i = 0; i < data.Length; i++) {
        crc ^= data[i];
        for (int b = 0; b < 8; b++) {
            uint mask = (crc & 1u) != 0 ? 0xFFFFFFFFu : 0u;
            crc = (crc >> 1) ^ (0xEDB88320u & mask);
        }
    }
    return ~crc;
}
'@ -Name 'Crc32Helper' -Namespace 'EdgeTapBuild' | Out-Null
}
$crc = [EdgeTapBuild.Crc32Helper]::Compute($body)

$stubBytes = [System.IO.File]::ReadAllBytes($StubExe)
$payloadOffset = [uint64]$stubBytes.Length
$manifestLen = [uint64]$manifestBytes.Length
$magic = [System.Text.Encoding]::ASCII.GetBytes('EDGETP04')

$outFs = [System.IO.File]::Create($OutExe)
try {
    $bw = New-Object System.IO.BinaryWriter($outFs)
    $bw.Write($stubBytes)
    $bw.Write($body)
    $bw.Write($payloadOffset)
    $bw.Write($manifestLen)
    $bw.Write([uint32]$crc)
    $bw.Write($magic)
    $bw.Flush()
} finally {
    $outFs.Dispose()
}

if (Test-Path $LegacyRootExe) { Remove-Item -Force $LegacyRootExe }
Copy-Item -Force $OutExe $CompatExe
$hash = (Get-FileHash -Path $OutExe -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content -Path $HashFile -Value "$hash  EdgeTap.exe" -Encoding ASCII
Set-Content -Path $CompatHashFile -Value "$hash  EdgeTap-Setup.exe" -Encoding ASCII
Write-Host "Standalone smooth launcher built: $OutExe ($((Get-Item $OutExe).Length) bytes, $([math]::Round((Get-Item $OutExe).Length/1MB, 2)) MB)"
Write-Host "CRC-32:  0x$($crc.ToString('x'))"
Write-Host "SHA-256: $hash"
