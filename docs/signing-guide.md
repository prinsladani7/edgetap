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

## Automated Signing Workflow (`.github/workflows/release.yml`)

EdgeTap includes an opt-in `workflow_dispatch` GitHub Actions workflow at `.github/workflows/release.yml` that builds, optionally signs (both the inner binaries before packaging and the final `dist\EdgeTap.exe` launcher after appending the payload), verifies signatures with `signtool verify /pa /v`, refreshes `checksums.txt` / `.sha256` files, and uploads the release artifacts.

To run it: **GitHub → Actions → `Signed Release (Opt-In)` → Run workflow** and enter `version` without a leading `v` (for example `0.27.0`).

### Option A — Microsoft Artifact Signing (recommended)

Configure these repository secrets (**Settings → Secrets and variables → Actions**):

| Secret | Value |
|---|---|
| `AZURE_TENANT_ID` | Microsoft Entra ID tenant ID |
| `AZURE_CLIENT_ID` | App registration / service principal client ID (assigned *Certificate Profile Signer* role) |
| `AZURE_CLIENT_SECRET` | Service principal client secret |
| `TRUSTED_SIGNING_ENDPOINT` | Region endpoint URL (e.g. `https://eus.codesigning.azure.net/`) |
| `TRUSTED_SIGNING_ACCOUNT` | Artifact Signing account name |
| `TRUSTED_SIGNING_PROFILE` | Public-trust certificate profile name |

### Option B — `.pfx` Code Signing Certificate

| Secret | Value |
|---|---|
| `CODESIGN_PFX_BASE64` | Base64-encoded `.pfx` certificate file |
| `CODESIGN_PFX_PASSWORD` | Password protecting the `.pfx` file |

The workflow writes the `.pfx` temporarily to `$env:RUNNER_TEMP` and deletes it inside a `finally` block. If neither secret set is configured, the workflow runs cleanly in `unsigned` mode without faking any signature.

## SignPath Foundation Open-Source Application Brief

Ready-to-paste details for applying at `https://signpath.org/` (free code signing for eligible OSS projects):

- **Project name:** EdgeTap
- **Repository:** `https://github.com/prinsladani7/edgetap` (public, MIT License)
- **Description:** Lightweight native Rust + Win32 Windows 11 laptop Precision Touchpad utility for edge sliders (volume, brightness, video seek), corner multi-tap shortcuts, and single-finger drawn shape gestures. Zero telemetry, zero network calls except optional user-triggered GitHub release checks, zero shell-injection surface.
- **Build system:** Reproducible GitHub Actions (`windows-latest`, `dtolnay/rust-toolchain@stable`, `cargo build --release --locked --target x86_64-pc-windows-msvc`).
- **Artifacts signed:** `edgetap.exe`, `ptp_probe.exe`, `Setup.exe`, and the standalone launcher `EdgeTap.exe` (with identical copy `EdgeTap-Setup.exe`).

## About Browser `Unconfirmed XXXXXX.crdownload` Files

While downloading any executable in Chrome or Chromium-based Edge, the **browser** creates a temporary file named `Unconfirmed <digits>.crdownload` inside `Downloads` until the download and Safe Browsing check finish, then automatically renames it to `EdgeTap.exe`. EdgeTap cannot hide or suppress that browser-managed file — if Explorer still shows an old icon after `EdgeTap.exe` appears (producing *"Item Not Found"* on delete), press **`F5`** to refresh the folder.

## Additional Best Practices

- Submit newly signed releases to Microsoft Security Intelligence if Defender flags a brand-new hash.
- Do **not** pack release binaries with UPX or obfuscators.
- Always publish `checksums.txt` (SHA-256) alongside the release archive.
