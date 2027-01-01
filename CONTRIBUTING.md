# Contributing to TinyBar

Thanks for helping improve TinyBar! Contributions of bug reports, documentation fixes, DSP/performance improvements, translations, and code changes are welcome.

## Development Setup

### Prerequisites

- [Node.js](https://nodejs.org/) 20+ and npm
- [Rust](https://rustup.rs/) 1.82+ (stable)
- Platform dependencies for [Tauri 2](https://v2.tauri.app/start/prerequisites/):
  - **Windows:** WebView2 Runtime (preinstalled on Windows 11) and MSVC Build Tools (`Desktop development with C++`)
  - **macOS:** Xcode Command Line Tools (`xcode-select --install`)
  - **Linux (Ubuntu/Debian):**
    ```bash
    sudo apt-get update && sudo apt-get install -y \
      libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf \
      xdg-utils libasound2-dev libgtk-3-dev libssl-dev
    ```

### Clone and Run

```bash
git clone https://github.com/kooal-111/tinybar.git
cd tinybar
npm install
npm run tauri dev
```

## Checks Before Opening a Pull Request

Run the frontend typecheck/build and the Rust test suite before pushing:

```bash
npm run typecheck
npm run build
cd src-tauri
cargo test
```

Optional real-model integration smoke test (requires starter model pack downloaded locally):

```bash
cargo test -- --ignored real_models_smoke
```

## Project Layout

- `src/` — React 19 + TypeScript + Vite frontend (main window, capsule, popover)
- `src-tauri/src/` — Rust backend (`audio.rs`, `asr.rs`, `translator.rs`, `models.rs`, `memory.rs`, `hotkeys.rs`, `storage.rs`, `tray.rs`, `win32.rs`, `commands.rs`)
- `src-tauri/vendor/tinyasr` — vendored pure-Rust ASR library (upstream: `dkaraush/tinyasr`)
- `src-tauri/vendor/tinytranslate` — vendored pure-Rust translation library (upstream: `dkaraush/tinytranslate`)
- `docs/assets/` — README screenshots and branding SVG

Please avoid editing `src-tauri/vendor/` directly unless synchronizing an upstream fix (and note the upstream commit/reference in your PR description).

## Pull Request Guidelines

1. Keep PRs focused and small — one feature or fix per PR.
2. Never commit local model files, personal paths, logs, credentials, or large temporary binaries.
3. Add or update unit tests when changing audio DSP, hotkey parsing, model unpacking, or storage logic.
4. For UI changes, test both `dark` and `light` themes and verify no regressions on non-Latin keyboard layouts when touching shortcut handling.
5. All contributions are licensed under the [Apache License 2.0](LICENSE).

## Reporting Bugs

Use the [Bug Report](.github/ISSUE_TEMPLATE/bug_report.yml) template and include your OS, TinyBar version, audio device type (avoid sharing personal identifiers), and steps to reproduce. For security vulnerabilities, please follow [SECURITY.md](SECURITY.md) instead of filing a public issue.
