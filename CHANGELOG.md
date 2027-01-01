# Changelog

All notable changes to TinyBar will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2027-01-01

Initial public release of **TinyBar** — a lightweight, fully offline desktop voice prompt dictation and 82-language translation utility built with Tauri 2, Rust, React 19, TypeScript, and Vite.

### Added

- **Always-ready tray architecture:** ShareX-style system tray lifecycle (`--minimized` autostart support), single-instance guard, automatic idle model unloading (default `5 min`, configurable `1` / `3` / `5` / `10` / `15 min` or `Never`), and manual RAM unload button.
- **Floating dictation capsule (`Alt+Space`):** always-on-top compact overlay for quick dictation with live streaming transcription, auto-paste into the previously focused window, and smart clipboard restoration (checks Windows clipboard sequence number, waits `650 ms`, and skips restore if the user copied newer content).
- **Instant `RU → EN` dictation (`Alt+Shift+D`):** dictate in Russian and automatically translate to English before pasting.
- **Selection quick-translate popover (`Alt+T`):** captures selected text into a floating popover with `Copy`, `Replace`, `Swap`, and `Open in Studio` actions.
- **Main studio window (`Alt+Shift+Space`) with 4 tabs:**
  - **Prompt Studio:** live streaming ASR with formatting presets (`Raw`, `For AI Agent`, `Short`), duration & word counts, and one-click copy or paste.
  - **Translator:** 82-language offline translation with native Telegram HTML tag & emoji preservation, tone control (`neutral` / `informal` / `formal`), speaker/addressee gender, plural "you", and beam search (`1` / `2` / `4`) with streaming output.
  - **History:** local JSON storage (capped at 500 unpinned entries, pinned items preserved), Unicode-aware case-insensitive search, pin/unpin, delete, and clear unpinned actions.
  - **Models & Settings:** model download manager with progress and cancel support, hotkey rebinding mapped by physical `e.code` (works seamlessly on Cyrillic and other non-Latin layouts), independent hotkey registration with conflict reporting (e.g., PowerToys owning `Alt+Space`), microphone picker, CPU thread count, autostart toggle, and theme switcher (`system` / `dark` / `light`).
- **Studio-grade audio DSP pipeline:**
  - Polyphase Hann-windowed-sinc anti-aliasing resampler (`48 kHz` / `44.1 kHz` → `16 kHz`).
  - `51 Hz` DC blocker / low-frequency rumble filter.
  - Smart stereo-microphone active-channel downmix (prevents `-6 dB` attenuation on single-channel USB interfaces).
  - Capture format support for `F32`, `I16`, `I32`, `U16`, `I8`, and `U8`.
- **Human-friendly pauses & punctuation:** configurable silence threshold (`Manual stop only`, `1.2s`, `2.0s` default, `3.5s`, `0.5s`) and optional `auto_period_on_pause` toggle (default **off** so brief pauses do not inject unwanted periods).
- **VAD-gated Auto-LID:** buffers ~`1.2 s` of Silero VAD-confirmed speech for `tinylid::Model::speech` and requires `≥ 0.75` confidence before switching away from the default language.
- **Safe atomic model installer:** validates single-segment filenames against path traversal, caps gzip decompression at `256 MiB`, and writes atomically via temporary file + `sync_all` + rename.
- **Cross-platform packaging & documentation:** Windows (`NSIS .exe`, `MSI .msi`, portable `.zip`), macOS (`arm64` & `x86_64` `.dmg`), Linux (`AppImage`, `.deb`), and `SHA256SUMS.txt` verification guide.

### Verification (v0.1.0, Windows 11, Ryzen 7 5700X)

- Idle tray RAM (`--minimized`, models unloaded): **30.39 MB** WorkingSet (**~30 MB**), **6.29 MB** private memory.
- Release artifacts: **3.84 MiB** Windows NSIS installer (`.exe`), **14.67 MB** standalone `.exe`.
- Starter model pack: **~95 MB** compressed download (~**110 MB** unpacked on disk).
- Automated tests: **27 unit tests passed, 0 failed** (14 kHz anti-aliasing rejection, 1 kHz speech preservation, DC blocker, smart stereo downmix, VAD-gated LID confidence threshold, atomic gzip unpacking with 256 MiB cap, hotkey normalization, storage round-trip).
- Integration smoke test: `real_models_smoke` passed (verified RU→EN HTML tag preservation: `Hi, <b>peace</b>!`).

[0.1.0]: https://github.com/kooal-111/tinybar/releases/tag/v0.1.0
