<div align="center">

<img src="docs/assets/hero-banner.svg" alt="TinyBar — Offline Voice Prompt Dictation and 82-Language Translator" width="100%" />

# TinyBar

**Lightweight, 100% offline voice prompt dictation and 82-language desktop translator.**  
Always ready in your system tray at **~30 MB RAM** — powered by pure-Rust [tinyasr](https://github.com/dkaraush/tinyasr) & [tinytranslate](https://github.com/dkaraush/tinytranslate).

[![Release](https://img.shields.io/github/v/release/kooal-111/tinybar?style=flat-square&color=0067c0)](https://github.com/kooal-111/tinybar/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/kooal-111/tinybar/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/kooal-111/tinybar/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555555?style=flat-square)](#download)
[![Idle RAM](https://img.shields.io/badge/idle%20RAM-~30%20MB-2ea44f?style=flat-square)](#measured-footprint--tests)

**[English](README.md) · [Русский](README.ru.md)**

[Download](#download) · [Screenshots](#screenshots) · [Features](#features) · [Shortcuts](#default-keyboard-shortcuts) · [Build from Source](#build-from-source)

</div>

---

## Why TinyBar?

Most dictation tools either stream your voice to the cloud or keep heavy runtimes resident in memory all day. **TinyBar** works like a classic tray utility (ShareX-style): it sits quietly at **~30 MB WorkingSet** when idle, wakes on a global hotkey to run fast on-device speech recognition or translation with zero telemetry, and automatically unloads model weights back out of RAM after you finish.

- **Local & private:** audio, transcripts, translations, and history stay on your device. No accounts, no API keys, no cloud inference.
- **Built for daily workflows:** floating dictation capsule with auto-paste, instant `RU → EN` voice prompts, selection quick-translate popover, and a 4-tab studio window.
- **Tiny footprint:** **3.84 MiB** Windows installer (`.exe`), **14.67 MB** standalone binary, and a **~95 MB** compressed starter model pack.

---

## Screenshots

### Prompt Studio (Dark)
<img src="docs/assets/studio-dark.png" alt="TinyBar Prompt Studio in dark mode" width="100%" />

### Translator — 82 Languages & HTML Tag Preservation (Dark)
<img src="docs/assets/translator-dark.png" alt="TinyBar Translator in dark mode" width="100%" />

### Models & Settings (Light)
<img src="docs/assets/settings-light.png" alt="TinyBar Models and Settings in light mode" width="100%" />

### Floating Overlays

| Dictation Capsule (`Alt + Space`) | Quick-Translate Popover (`Alt + T`) |
| :---: | :---: |
| <img src="docs/assets/capsule.png" alt="TinyBar floating dictation capsule" width="420" /> | <img src="docs/assets/popover.png" alt="TinyBar selection quick-translate popover" width="340" /> |

---

## Features

- **Always-Ready Tray Lifecycle**
  - ShareX-style background app (`--minimized` autostart support) with single-instance guard.
  - Automatic idle RAM unloading (**5 min** default; configurable `1`, `3`, `5`, `10`, `15 min`, or **Never**) plus a manual **Unload** button.
- **Floating Dictation Capsule (`Alt + Space`)**
  - Live streaming transcription directly over your active app.
  - Auto-pastes into the previously focused window with **smart clipboard restore**: verifies the Windows clipboard sequence number, waits **650 ms**, and skips restoration if you copied something newer.
- **Instant `RU → EN` Dictation (`Alt + Shift + D`)**
  - Speak in Russian, translate locally to English, and paste straight into your AI agent, IDE, or chat.
- **Selection Quick-Translate Popover (`Alt + T`)**
  - Captures selected text into an always-on-top popover with **Copy**, **Replace**, **Swap**, and **Open in Studio**.
- **Main Studio Window (`Alt + Shift + Space`) — 4 Tabs**
  - **Prompt Studio:** live streaming ASR with formatting presets (`Raw`, `For AI Agent`, `Short`), live clock/word count, and quick actions.
  - **Translator:** **82 languages**, native Telegram HTML tag & emoji preservation (`<b>`, `<i>`, `<u>`, `<s>`, `<spoiler>`, `<blockquote>`, `<a>`, `<code>`, `<pre>`, `<emoji>`), tone (`neutral` / `informal` / `formal`), speaker/addressee gender, plural *you*, and beam search (`1` / `2` / `4`) with streaming output.
  - **History:** local JSON history (up to 500 unpinned entries; pinned items preserved), Unicode-aware search, pin/unpin, delete, and clear unpinned.
  - **Models & Settings:** model download manager with progress & cancel, hotkey rebinding mapped by physical **`e.code`** (works reliably on Cyrillic and other non-Latin layouts), independent registration with conflict detection (e.g., PowerToys owning `Alt+Space`), microphone picker, CPU thread count, autostart, and theme (`system` / `dark` / `light`).
- **Studio-Grade Audio DSP**
  - Polyphase Hann-windowed-sinc anti-aliasing resampler (`48 kHz` / `44.1 kHz` → `16 kHz`).
  - `51 Hz` DC blocker / low-frequency rumble filter.
  - Smart stereo-microphone active-channel downmix (prevents `-6 dB` attenuation on single-channel USB interfaces).
  - Supports `F32`, `I16`, `I32`, `U16`, `I8`, and `U8` capture formats.
- **Human-Friendly Pauses & Punctuation**
  - Configurable silence threshold: **Manual stop only**, **1.2 s**, **2.0 s** (default), **3.5 s**, or **0.5 s**.
  - Optional **`auto_period_on_pause`** toggle (**off by default**) so thinking pauses do not insert unwanted periods.
- **VAD-Gated Auto-LID**
  - Buffers **~1.2 s** of Silero VAD-confirmed speech (`tinylid::Model::speech`) and requires **≥ 0.75** confidence before switching away from your default language.

---

## Default Keyboard Shortcuts

| Action | Default Shortcut | Notes |
| :--- | :--- | :--- |
| Floating dictation capsule | `Alt + Space` | Toggle start/stop; auto-pastes into active app |
| Instant `RU → EN` dictation | `Alt + Shift + D` | Dictate Russian, paste English translation |
| Translate selected text | `Alt + T` | Opens quick-translate popover |
| Open Studio window | `Alt + Shift + Space` | Shows the 4-tab main window |

All shortcuts can be rebound in **Models & Settings**. Conflicts (for example, if Microsoft PowerToys Run owns `Alt+Space`) are detected per shortcut so other bindings keep working.

---

## Download

Get the latest binaries from **[GitHub Releases](https://github.com/kooal-111/tinybar/releases/latest)** (`v0.1.0`):

| Platform | Architecture | Package |
| :--- | :--- | :--- |
| **Windows 10/11** | `x64` | NSIS Installer (`.exe`) — *3.84 MiB* |
| **Windows 10/11** | `x64` | MSI Installer (`.msi`) |
| **Windows 10/11** | `x64` | Portable archive (`.zip`) |
| **macOS** | Apple Silicon (`arm64`) | Disk Image (`.dmg`) |
| **macOS** | Intel (`x86_64`) | Disk Image (`.dmg`) |
| **Linux** | `x64` | AppImage (`.AppImage`) |
| **Linux** | `x64` | Debian package (`.deb`) |

### Verify Integrity (`SHA256SUMS.txt`)

Every release includes a `SHA256SUMS.txt` checksum file.

**Windows (PowerShell):**
```powershell
Get-FileHash .\TinyBar* -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

**macOS / Linux (Bash):**
```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

### Unsigned Binary & Platform Notes

v0.1.0 binaries are not yet code-signed:

- **Windows (SmartScreen):** click **More info → Run anyway** after verifying the SHA-256 checksum.
- **macOS (Gatekeeper & Permissions):**
  1. Remove the quarantine attribute after dragging TinyBar to `/Applications`:
     ```bash
     xattr -cr /Applications/TinyBar.app
     ```
  2. Grant **Microphone** and **Accessibility** permissions in **System Settings → Privacy & Security** so dictation, selection capture, and auto-paste work.
- **Linux:**
  - For `.AppImage`, mark it executable first:
    ```bash
    chmod +x TinyBar*.AppImage
    ```
  - For automatic selection capture and auto-paste, install **`xdotool`** (X11) or **`wtype`** (Wayland). Without them, TinyBar still copies results to the clipboard.

---

## Models & Local Storage

Models are **not** bundled inside the installer or this repository. On first run, open **Models & Settings** to download the starter pack (**~95 MB** compressed, **~110 MB** unpacked on disk):

- `en-ru-uk.tzf` — quantized Zipformer ASR pack (English, Russian, Ukrainian)
- `silero_vad.onnx` — Silero voice activity detection
- `tinylid.bin` — spoken language identifier
- `tinypar.tpar` — paragraph formatter
- `core.ttpack`, `ru*.ttpack`, `en*.ttpack` — modular `tinytranslate` packs

Downloads use single-segment filename validation, a **256 MiB** gzip decompression cap, and atomic file replacement (`*.tmp` + `sync_all` + rename).

Default per-user models directory (derived via `directories::ProjectDirs::from("dev", "tinybar", "TinyBar")`):

| OS | Default Models Directory |
| :--- | :--- |
| **Windows** | `%LOCALAPPDATA%\tinybar\TinyBar\data\models` |
| **macOS** | `~/Library/Application Support/dev.tinybar.TinyBar/models` |
| **Linux** | `~/.local/share/tinybar/models` |

---

## Measured Footprint & Tests

All numbers below were directly measured on **Windows 11 (Ryzen 7 5700X)** for `v0.1.0`:

| Metric | Measured Value |
| :--- | :--- |
| Idle tray RAM (`--minimized`, models unloaded) | **30.39 MB** WorkingSet (**~30 MB**), **6.29 MB** private |
| Windows NSIS installer (`.exe`) | **3.84 MiB** |
| Standalone executable (`.exe`) | **14.67 MB** |
| Starter model pack | **~95 MB** download / **~110 MB** unpacked |
| Unit tests (`cargo test`) | **27 passed, 0 failed** |
| Real-model smoke test (`real_models_smoke`) | **Passed** (RU→EN HTML preservation: `Hi, <b>peace</b>!`) |

Unit test coverage includes: 14 kHz anti-aliasing filter rejection, 1 kHz speech preservation, DC blocker, smart stereo downmix, VAD-gated LID confidence threshold, atomic gzip unpacking with 256 MiB cap, hotkey normalization, and storage round-trip.

---

## Architecture & Tech Stack

- **Desktop shell & backend:** [Tauri 2](https://tauri.app/) (Rust 1.82+, `cpal`, `arboard`, `tokio`, `reqwest` with `rustls-tls`, `window-vibrancy`)
- **Frontend:** React 19, TypeScript 5.8, Vite 6
- **ML engines (vendored pure-Rust, Apache-2.0):**
  - [`src-tauri/vendor/tinyasr`](src-tauri/vendor/tinyasr) — upstream [`dkaraush/tinyasr`](https://github.com/dkaraush/tinyasr)
  - [`src-tauri/vendor/tinytranslate`](src-tauri/vendor/tinytranslate) — upstream [`dkaraush/tinytranslate`](https://github.com/dkaraush/tinytranslate)

---

## Build from Source

### Prerequisites

- **Node.js** 20+ and `npm`
- **Rust** 1.82+ (stable)
- **Windows:** WebView2 Runtime (built into Windows 11) + MSVC Build Tools (*Desktop development with C++*)
- **macOS:** Xcode Command Line Tools (`xcode-select --install`)
- **Linux (Ubuntu / Debian):**
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf \
    xdg-utils libasound2-dev libgtk-3-dev libssl-dev
  ```

### Build & Run

```bash
git clone https://github.com/kooal-111/tinybar.git
cd tinybar
npm install

# Run in development mode
npm run tauri dev

# Typecheck, build frontend, and run Rust unit tests
npm run typecheck
npm run build
cd src-tauri && cargo test && cd ..

# Produce release installers for your platform
npm run tauri build
```

---

## Documentation & Governance

- [Changelog](CHANGELOG.md)
- [Contributing Guide](CONTRIBUTING.md)
- [Security Policy](SECURITY.md)
- [Third-Party Attributions (`NOTICE`)](NOTICE)
- [License (`Apache-2.0`)](LICENSE)

## License

Licensed under the [Apache License, Version 2.0](LICENSE).  
Vendored engines (`tinyasr`, `tinytranslate`) are also Apache-2.0 — see [NOTICE](NOTICE) for full attributions.
