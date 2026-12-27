# Code Signing & SmartScreen Guide (Public Release)

EdgeTap ships as unsigned Windows binaries for open-source distribution until a trusted Authenticode certificate is configured. **There is no code trick or workaround to remove Microsoft Defender SmartScreen ("Windows protected your PC") for other users** — the only legitimate solution is signing every executable with a trusted code-signing certificate (and building download reputation).

## Why SmartScreen Appears Today

When any user downloads a fresh `.exe` from GitHub in Chrome/Edge, Windows attaches the Mark-of-the-Web (`Zone.Identifier`) and asks SmartScreen to verify the publisher:
- Unsigned binaries show **"Windows protected your PC"** → **`More info` → `Run anyway`**.
- Self-signed certificates are **not** trusted on other PCs and do not remove SmartScreen.
- Stripping `Zone.Identifier` or packing with UPX cannot protect other downloaders and often makes antivirus false positives worse.

## Legitimate Ways to Remove the SmartScreen Popup

1. **Microsoft Artifact Signing (formerly Trusted Signing) — Recommended for Windows indie apps**
   - Low monthly cost (~`$9.99/mo`), managed cloud HSM keys, integrates cleanly with GitHub Actions (`azure/trusted-signing-action`).
   - Builds SmartScreen reputation quickly on Windows 11.
2. **SignPath Foundation — Free for eligible open-source projects**
   - MIT-licensed public GitHub repos built reproducibly via GitHub Actions can apply at `https://signpath.org/`.
3. **OV / EV Code Signing Certificate** (DigiCert, Sectigo, SSL.com, GlobalSign)
   - Hardware token or cloud HSM required since June 2023. Sign `edgetap.exe`, `ptp_probe.exe`, `Setup.exe`, and the final `EdgeTap.exe` / `EdgeTap-Setup.exe`.

## Signing Steps (`signtool.exe` from the Windows SDK)

Sign the inner binaries **before** running `scripts\build-installer.ps1`, then sign `dist\EdgeTap.exe` (and `dist\release-assets\EdgeTap-Setup.exe`) **after** appending the overlay payload so signatures remain valid:

```powershell
# 1. Sign inner binaries before packaging
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a `
  target\x86_64-pc-windows-msvc\release\edgetap.exe `
  target\x86_64-pc-windows-msvc\release\ptp_probe.exe `
  target\x86_64-pc-windows-msvc\release\Setup.exe

# 2. Package EdgeTap.exe
.\scripts\package.ps1; .\scripts\build-installer.ps1

# 3. Sign final standalone launcher
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a `
  dist\EdgeTap.exe dist\release-assets\EdgeTap-Setup.exe

# 4. Verify signatures
signtool verify /pa /v dist\EdgeTap.exe
```

## Additional Best Practices

- Submit newly signed releases to Microsoft Security Intelligence if Defender flags a brand-new hash.
- Do **not** pack release binaries with UPX or obfuscators.
- Always publish `checksums.txt` (SHA-256) alongside the release archive.
