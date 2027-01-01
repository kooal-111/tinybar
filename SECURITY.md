# Security Policy

## Supported Versions

Only the latest release receives security fixes.

| Version | Supported |
| ------- | --------- |
| `0.2.x` | Yes       |
| `< 0.2` | No        |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately through **GitHub Private Vulnerability Reporting**:

1. Open [https://github.com/kooal-111/tinybar/security/advisories/new](https://github.com/kooal-111/tinybar/security/advisories/new).
2. Include a clear description of the issue, affected version/platform, steps to reproduce, and potential impact.

If you do not have access to the advisory form, open a minimal issue asking the maintainers for a private contact channel without sharing exploit details.

### What to Expect

- We aim to acknowledge reports within **3 business days**.
- We will share a remediation plan or status update as soon as the issue is reproduced.
- Once a fix is released, we will credit reporters who wish to be acknowledged.

## Security Model & Privacy

TinyBar is designed to run **100% locally** after optional model downloads:

- **No telemetry or cloud inference:** microphone audio, transcripts, translations, and history never leave your machine.
- **Explicit network access only:** outbound HTTPS requests occur solely when the user explicitly downloads or updates model packs from the upstream repositories (`huggingface.co/TelegramMessenger/TinyASR` and `raw.githubusercontent.com/dkaraush/tinytranslate`).
- **Download safety:** model filenames are validated as single path segments (rejecting traversal, separators, drive prefixes, and NUL bytes), gzip decompression is capped at **256 MiB**, and unpacked files are written atomically (`*.tmp` + `sync_all` + rename).
- **Clipboard hygiene:** when clipboard restoration is enabled, TinyBar tracks the OS clipboard sequence number on Windows before restoring after auto-paste so newer items copied by the user are not overwritten.
- **Restrictive WebView CSP:** configured in `src-tauri/tauri.conf.json` (`default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; script-src 'self'`).
- **Unsigned default builds:** default community release installers are unsigned unless code-signing certificates are configured (see `docs/CODE_SIGNING.md`). Always verify downloads against `SHA256SUMS.txt` published with the release; in-app updates via `tauri-plugin-updater` are verified with Ed25519 minisign signatures.
