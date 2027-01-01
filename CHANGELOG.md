# Changelog

All notable changes to TinyBar will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2027-01-01

Major feature, accuracy, and platform capability upgrade adding Personal Vocabulary Context Biasing, zero-dependency Drag & Drop Audio/Video Transcription, Screen Region OCR Translation, System Audio Live Subtitles, full 82-language Auto-Translator, and In-App Auto-Updater.

### Added

- **Personal Dictionary & IT Vocabulary (`Session::set_context_phrases`):** configurable custom hotword list (with 1-click IT stack preset: `Tauri`, `TypeScript`, `Playwright`, `Docker`, `TON`, `GitHub`, etc.) biasing `tinyasr` beam search so technical terms, brand names, and project identifiers are recognized accurately inside Russian and multilingual speech.
- **5th Tab — Media & Screen (`Файлы и экран`) with Drag & Drop File Transcription:**
  - Pure-Rust offline decoding via `symphonia` + `symphonia-opus` (`.ogg` Telegram voice messages, `.mp3`, `.wav`, `.flac`, `.m4a`, `.aac`, `.mp4`, `.mkv`, `.webm`) — zero external `ffmpeg` requirement for end users, plus automatic `CREATE_NO_WINDOW` system `ffmpeg` fallback for exotic video codecs.
  - Chunked constant-memory `tinyasr::Transcription` (`~2–3 MB` sliding buffer) at `50–150×` realtime speed with `tinypar` paragraphing, word timestamps, 1-click translation, and `.txt` / `.srt` subtitle export.
- **Screen Region OCR → Offline Translation (`Alt+Shift+T`):** ShareX-style fullscreen selection overlay with frozen screen preview, `2×` small-glyph upscaling, native OS offline OCR (`Windows.Media.Ocr` on Windows 10/11, `Vision` on macOS, `tesseract` on Linux — `0 MB` extra model download), and instant `tinytranslate` popover display.
- **System Audio Live Subtitles & Translation (`Alt+Shift+S`):** captures desktop audio via WASAPI Loopback (Windows) / monitor sources (Linux/macOS), streams live recognition with pause-heartbeat sentence flushing, and displays real-time translated subtitles in a floating always-on-top Acrylic bar with click-through mode.
- **Full 82-Language Catalog, Auto-Detect & Live Streaming Translation:**
  - Expanded model catalog to **123 downloadable packs** (all **82 `tinytranslate` language packs** + `core.ttpack`, and all **37 `tinyasr` `.tzf` packs** + `silero_vad.onnx`, `tinylid.bin`, `tinypar.tpar` covering 75+ spoken languages).
  - Automatic source text language detection (`Авто`) across Cyrillic, Latin, CJK, Arabic, Hebrew, Devanagari, Greek, Thai, Hangul, Kana, Georgian, and Armenian scripts.
  - `320 ms` debounced live auto-translation while typing in `Translator`, plus inline 1-click download prompt for missing language packs.
  - Live sentence-by-sentence `RU → EN` streaming translation during active voice dictation in both `Prompt Studio` and the floating `Capsule`.
- **Obsidian Glass & Tactile Studio UI (`60 FPS`):** real-time 16-band Constant-Q Goertzel voice spectrum analyzer (`125–5650 Hz`) computed in Rust with zero heap allocations, 60 FPS HiDPI Canvas wave + dynamic vocal aura (`--voice-energy`) that halts to `0% CPU` when idle, spring-sliding navigation & segmented controls, word-by-word live speech reveal, zero-RAM live microphone tester, and optional Web Audio glass earcons.
- **Hands-Free Capsule Keys & Push-to-Talk UX:** scoped ephemeral `Esc` (cancel) and `Enter` (insert) global hotkeys active strictly while the non-focusing dictation capsule or OCR overlay is visible, plus quick `Toggle / Hold (Push-to-Talk)` mode switcher.
- **1-Click Auto-Updater (`tauri-plugin-updater`) & Code Signing Pipeline:** Ed25519 signed update support (`latest.json`), in-app update check & install card in Settings, SHA-pinned GitHub Actions, optional Windows Authenticode / SignPath OSS signing, and macOS signing guide (`docs/CODE_SIGNING.md`).

### Fixed & Polished

- **Cryptographic Model Integrity:** pinned upstream `tinytranslate` model commit URL, added `SHA-256` digest verification for all 11 starter model files, and added `TTPACK03` / binary header validation prior to atomic rename.
- **Unified `Short` (`Кратко`) Prompt Preset:** unified filler-word stripping and sentence cleanup across Rust (`asr::format_prompt_preset`) and React (`src/lib/promptPresets.ts`).
- **Dynamic System Tray Menu:** rebinding global shortcuts in Settings now updates system tray menu shortcut hints immediately without restarting TinyBar.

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

[0.2.0]: https://github.com/kooal-111/tinybar/releases/tag/v0.2.0
[0.1.0]: https://github.com/kooal-111/tinybar/releases/tag/v0.1.0
