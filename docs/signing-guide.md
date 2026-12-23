# Code Signing & Distribution Guide (Public Release)

EdgeTap ships initially as an unsigned portable ZIP for local testing and evaluation. Before distributing publicly to end users, sign both executables (`edgetap.exe` and `ptp_probe.exe`) with an Authenticode certificate and RFC 3161 timestamp.

## Signing Steps (Developer Machine with Certificate)

```powershell
# Example using signtool.exe from the Windows SDK
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a edgetap.exe ptp_probe.exe

# Verify signatures
signtool verify /pa /v edgetap.exe ptp_probe.exe
```

## SmartScreen Expectation

- Authenticode signing establishes publisher identity and protects binaries from tampering, **but it does not guarantee zero Windows SmartScreen warnings** for newly published executables until reputation builds.
- Do **not** pack release binaries with UPX or aggressive executable packers, as packers commonly trigger false-positive antivirus heuristics.
- Always publish `checksums.txt` (SHA-256) alongside the release archive.
