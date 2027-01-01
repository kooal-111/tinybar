# Code Signing & Auto-Updater Guide (TinyBar)

TinyBar `v0.2.0+` ships with full support for:
1. **1-click In-App Auto-Updates** (`tauri-plugin-updater` verifying minisign Ed25519 `.sig` bundles and `latest.json` on GitHub Releases).
2. **Windows Authenticode Signing** (removes Windows SmartScreen warnings via free OSS signing through [SignPath Foundation](https://about.signpath.io/product/open-source), Azure Trusted Signing, or a standard `.pfx` code-signing certificate).
3. **macOS Code Signing & Apple Notarization** (defaults to clean ad-hoc `codesign --sign -` when secrets are omitted, and upgrades automatically to Developer ID + Apple Notarization when secrets are added).

> **Zero-config fallback:** If none of the signing secrets below are configured in GitHub Repository Secrets, `.github/workflows/release.yml` still builds and publishes all installers (`NSIS .exe`, `MSI .msi`, Portable `.zip`, macOS `.dmg`, Linux `.AppImage` & `.deb`, and `SHA256SUMS.txt`) cleanly without failing.

---

## 1. Enabling 1-Click Auto-Updater (`TAURI_SIGNING_PRIVATE_KEY`)

TinyBar's public verification key is configured in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).

To sign updates in GitHub Actions so installed copies of TinyBar can update in 1 click:

1. Generate (or reuse your existing) Tauri minisign keypair **outside** the git repository:
   ```bash
   npx tauri signer generate -w ~/.tinybar-keys/tinybar-updater.key
   ```
2. Ensure the contents of `~/.tinybar-keys/tinybar-updater.key.pub` match `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
3. In GitHub → **Settings → Secrets and variables → Actions**, add:
   - `TAURI_SIGNING_PRIVATE_KEY` — full text content of `tinybar-updater.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — key password (leave unset or empty if generated passwordless)

When `TAURI_SIGNING_PRIVATE_KEY` is present, `release.yml` automatically signs every platform bundle, uploads `.sig` signatures, and generates `latest.json` on the GitHub Release.

---

## 2. Windows Authenticode Signing (Removing SmartScreen Warnings)

### Option A — Free Open-Source Signing via SignPath Foundation (Recommended for OSS)
Open-source Apache-2.0 projects qualify for free Windows code signing via **SignPath Foundation**:
1. Apply at <https://about.signpath.io/product/open-source> linking `https://github.com/kooal-111/tinybar`.
2. Connect SignPath's GitHub Action to sign `tinybar.exe`, `TinyBar_*_x64-setup.exe`, and `TinyBar_*_x64_en-US.msi` produced by `.github/workflows/release.yml`.

### Option B — Standard Authenticode `.pfx` Certificate in GitHub Secrets
`release.yml` includes a built-in `signtool.exe` step (`SHA-256` + DigiCert RFC-3161 timestamp) that activates automatically when you add:
- `WINDOWS_CERTIFICATE` — Base64-encoded `.pfx` certificate (`[Convert]::ToBase64String([IO.File]::ReadAllBytes("cert.pfx"))`)
- `WINDOWS_CERTIFICATE_PASSWORD` — Password for the `.pfx` file

---

## 3. macOS Developer ID & Apple Notarization

By default, macOS builds in `release.yml` apply ad-hoc signing (`APPLE_SIGNING_IDENTITY="-"`), allowing users on macOS Sequoia / Sonoma to run TinyBar after clearing quarantine (`xattr -cr /Applications/TinyBar.app`).

To enable full Gatekeeper notarization without `xattr`:
1. Export your **Developer ID Application** certificate from Keychain Access as `.p12` and Base64-encode it (`base64 -i cert.p12 | pbcopy`).
2. Add the following GitHub Actions secrets:
   - `APPLE_CERTIFICATE` — Base64-encoded `.p12` certificate
   - `APPLE_CERTIFICATE_PASSWORD` — `.p12` export password
   - `APPLE_SIGNING_IDENTITY` — e.g. `Developer ID Application: Your Name (TEAMID)`
   - `APPLE_ID` — Apple Developer email
   - `APPLE_PASSWORD` — App-specific password generated at <https://appleid.apple.com>
   - `APPLE_TEAM_ID` — 10-character Apple Developer Team ID
