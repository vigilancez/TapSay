# Changelog

All notable changes to **TapSay** are documented in this file.

## [2.1.0] - 2027-01-03

### Added
- **Multi-Line Auto-Expanding Floating Overlay**: Rebuilt the native Win32/GDI+ floating capsule so long live transcripts wrap cleanly and expand upward up to 5 visible lines (`170–560 × 46–166 px`) from a pinned bottom anchor with smooth 60 fps animation and a soft top-edge fade when scrolling past 5 lines (errors also wrap cleanly instead of clipping).
- **Personalization Tab (`Settings → Personalization`)**: New dedicated sidebar tab offering **5 overlay layouts** (`Left Centered` [default], `Right Centered`, `Bottom Centered`, `Top Centered`, `Top Status Header`) and **6 logarithmic dBFS audio visualizers** (`Dynamic Waveform` [default], `RGB Level Meter`, `Monochrome Level Meter`, `Center-Symmetric Meter`, `Vertical RGB Meter`, `Vertical Monochrome Meter` — vertical meters are dynamically height-matched and enabled exclusively on Left/Right layouts), persisted in portable backups.
- **Automatic Persistent Live Screen Preview**: Opening **Settings → Personalization** automatically displays the real native floating capsule on screen (switchable between `Multi-line` [default], `Single-line`, and `AI Multi-line` scenes) so layout, visualizer, and light/dark theme changes morph live in real time; automatically hides on leaving the tab, window blur/minimize, closing Settings, or starting real dictation.

### Changed
- **Cleaner Capsule Visuals**: Removed the redundant right-side pulsing status dot from the floating overlay so the visualizer and text breathe with symmetric padding.

---

## [2.0.2] - 2027-01-02

### Added
- **Target Window Lock on Typing**: Captures the foreground window when recording starts and checks before pasting as well as throughout `SendInput` typing. If you switch windows while waiting for ASR or AI Polish, typing is intercepted instead of landing in the wrong app (saved to History, or copied to the clipboard with Win+V suppression when History is disabled).
- **History Toggle & Single-Item Delete**: Added a **Save recognition history** switch in **Settings → History** (when off, PC voice, phone mic, and phone direct text are not written to disk) plus a per-item delete button (`×`) on every history card.

### Fixed
- **Zero Audio Upload on Cancel (OpenAI-Compatible)**: Cancelling via `Esc`, `<250 ms` accidental-bump discard, or audio errors now skips tail flush and discards buffered PCM without sending HTTP requests to OpenAI-compatible servers.
- **Immediate Disconnect on Pairing Reset / Toggle Off**: Resetting the pairing secret or disabling LAN / Bluetooth now actively disconnects all existing phone sessions (cancelling any in-flight recording instead of submitting it). `reset_pairing` persists to disk before committing in-memory secrets, and changing only the QR display address (`lan_host`) no longer disconnects active phones.
- **Clipboard Restore Reliability**: Restores an initially empty clipboard back to empty (no lingering dictated text), rolls back on write failure, and inherits the original pre-dictation clipboard across consecutive pastes.
- **ASR State Machine Fixes**: Caches early server `Final` transcripts received before key release for zero-wait insertion; surfaces real backend errors during the finishing phase when no partial draft exists (instead of falsely showing *"Didn't catch that"*) while still inserting partial drafts with a brief notice.
- **Backup & Proxy Hygiene**: Strips `user:pass@` proxy credentials when exporting backups without API keys, enforces `.no_proxy()` on HTTP clients when TapSay's global proxy switch is off, and explicitly rejects unsupported `https://` proxy URLs.
- **Stable History IDs & HID I/O Safety**: Uses stable UUIDs for history re-polishing (preventing index-shift overwrites when new dictations arrive) and waits for `GetOverlappedResult` after `CancelIoEx` on TapSay Deck LED write timeouts.

### Changed
- **Decoupled Android Versioning**: Aligned `android/app/build.gradle.kts` (`1.3.0`, `versionCode 6`) with the published signed APK; Windows-only releases now reference `TapSayMic-1.3.0.apk` directly without renaming unchanged APKs.

---

## [2.0.1] - 2027-01-02

### Added
- **Unsaved Changes Protection & `Ctrl+S`**: Settings window now supports `Ctrl+S` quick save and displays a dark/light-themed 3-way confirmation dialog (**Save & Close / Discard / Cancel**) when closing with unsaved changes (`×` or `Alt+F4`).
- **Corrupt Config Auto-Backup**: If `config.json` fails to parse on startup, TapSay automatically preserves a copy as `config.json.corrupt.bak` before falling back to defaults so API keys are never overwritten.

### Changed
- **Safer Fresh-Install Defaults**: New installations (with no existing `config.json`) now keep natural punctuation (`punctuation_to_space = false`) and keep LAN Phone Mic disabled until enabled (`lan_enabled = false`, avoiding first-launch Windows Firewall popups). Existing user configs are untouched.
- **Security & Hardening**: Enabled strict local CSP in `tauri.conf.json`, redacted proxy credentials (`user:pass@` → `***@`) in proxy error logs, removed obsolete legacy WebView overlay files, and refreshed README & website screenshots (`docs/desktop.png`).

### Fixed
- Fixed an issue where typing errors (`sent == 0` or partial rejection) left the error floating capsule visible on screen indefinitely without auto-hiding.
- Fixed a race condition where stale ASR errors could interrupt a newer recording session or tear down audio capture handles synchronously on the async executor thread.
- Fixed missing dirty-state tracking when switching the Output Mode slider (`Clipboard Paste` / `SendInput`) and completed English localization across dynamic settings labels, window titles, and native Win32 file dialogs.

---

## [2.0.0] - 2027-01-01

### Added
- **Five ASR Backends**: Unified flat selector for **Doubao** (Seed-ASR 2.0 `bigmodel_async` / `bigmodel_nostream`, dual-pass refinement `enable_nonstream`, `enable_ddc`), **Qwen** (`Qwen 3.1 Voice Message` / `Qwen 4 Streaming` / `Qwen 3.1 Streaming` across all 6 DashScope regions, optional Workspace ID, `vad_model`, `max_sentence_silence`, `keep_dialect`, `disfluency_removal`, `intermediate_result`), **Gemini Live** (`gemini-transcribe-live-1`, `VERBATIM` / `SMART`), **Deepgram** (`Nova-3` multilingual / `Nova-2`, `smart_format`), and **OpenAI-Compatible** (one-click presets for Groq Fast, OpenAI, and Local Server). Custom hotwords are automatically forwarded across all 5 backends.
- **Dynamic Island Adaptive Floating Capsule**: Rebuilt the native Win32/GDI+ layered overlay as a compact pill (`170–480 × 46 px`) that expands smoothly with live captions, featuring a 5-bar logarithmic dBFS waveform, smooth tail-scrolling with left-edge fade, AI purple sparkle badge, and zero resident Chromium.
- **Smart Stealth Clipboard Restore (Text + Screenshots + Files)**: Clipboard Paste mode now backs up and restores plain text (`CF_UNICODETEXT`), screenshots (`PNG` / `CF_DIB` / `CF_DIBV5`, up to 64 MB), and Explorer copied/cut file paths (`CF_HDROP` + `Preferred DropEffect`) while suppressing Win+V history and cloud sync.
- **Decoupled 3-Way Trigger Modes & Peripherals-Only Mode**: Keyboard Primary, Dedicated AI Key, and TapSay Deck Hardware Keys each independently support **Hold to Talk** (default, ignores `<250 ms` accidental bumps), **Click to Toggle**, and **Hybrid**. Added toggles to disable keyboard trigger keys for zero-hotkey peripherals-only operation, plus AI **Merge into Primary Key** mode.
- **Global Network Proxy (`HTTP` & `SOCKS5`)**: Dedicated **Network** tab with full WebSocket + HTTP proxy support (including an in-process loopback bridge for SOCKS5 over `reqwest`), credential authentication, one-click proxy testing, and automatic loopback (`127.0.0.1` / `localhost` / `[::1]`) bypass.
- **Lazy Cloud Connect, Mid-Pause Keepalive & 30s Silence Auto-Stop**: Delays opening cloud sessions until voice is detected (zero billing & zero `45000081` idle timeouts before speaking), sends lightweight 200 ms keepalives every 5 s during mid-utterance pauses, and cleanly finishes or cancels after 30 s of continuous silence.
- **TapSay Deck USB HID Support**: Native zero-crate Win32 `hid.dll` / `setupapi.dll` driver with live visual callout stage, 6-slot customizable knob/key mapping, and status-synced RGB ring control.
- **Settings Polish**: Bottom-left SVG Moon/Sun theme toggle, real-time history auto-refresh with live item counter (default retention raised to 500 items / 30 days), studio vertical logarithmic dBFS mic VU meter with peak hold, and Official Website & GitHub quick links in About.

---

## [1.3.0] - 2026-12-27

### Added
- **Full Bilingual UI (Windows & Android)**: Both Windows (Settings window, system tray menu, native GDI+ overlay) and Android follow system language by default, with instant 3-way switching (`System` / `简体中文` / `English`).
- **Check for Updates**: Manual update check button in **Settings → About** querying GitHub Releases.
- **ASR Connection Test & Mic Level Meter**: One-click connection/auth test for Doubao, Qwen-ASR, and OpenAI-compatible endpoints, plus a live microphone level meter in **Settings → Trigger & Recording** (auto-stops after 30s or when leaving the tab).
- **Project & CI Governance**: Added MIT `LICENSE`, self-hosted [setup guide](docs/setup-guide.md), `CHANGELOG.md`, GitHub Issue templates, and GitHub Actions release workflow.

### Fixed
- Replaced legacy third-party tutorial link in Settings with our own repository setup guide and updated outdated text in **Settings → About**.

---

## [1.2.1] - 2026-12-27

### Fixed
- **Windows Hotkey Capture**: Reworked shortcut rebinding in Settings to capture `keydown` directly while temporarily suspending the low-level hook, fixing cases where clicking "Modify" stayed stuck on "Press new key…".

### Changed
- **Unified Android Theme**: Aligned Android Dark (`#1B1B1B` / `#262626` / `#333333`) and Light (`#EEF2F9` / `#FFFFFF` / `#D6DCEA`) backgrounds, cards, borders, and text colors with Windows while preserving the signature blue mic button and active device pill.
- **Website & README**: Updated both Windows & Android screenshots and added a dedicated **Remote Desktop & VM Compatibility** section to the website.

---

## [1.2.0] - 2026-12-27

### Added
- **Remote Desktop & VM Hotkey Compatibility**: Optional mode in **General Settings** (off by default) driven by zero-polling `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`, seamlessly re-topping `WH_KEYBOARD_LL` only when switching into 20+ known RDP, remote-control, and VM clients.
- **General Settings & On-Demand Elevation**: Default `asInvoker` standard-user startup (zero UAC on launch, corporate-PC friendly), one-click **Restart as Administrator**, persistent **Always launch as admin** toggle, dual-mode autostart (HKCU Run / Scheduled Task), and prominent low-privilege sidebar button.
- **Refreshed Desktop UI & Bilingual Installer**: Unified 19×19 linear SVG sidebar icons, enlarged navigation typography, active left indicator bar, subtle card borders, and 0-warning Simplified Chinese / English Inno Setup installer.

---

## [1.1.0] - 2026-12-26

### Added
- **AI Polish (Dual Hotkey)**: Dedicated secondary hotkey (default `Right Ctrl`) and Android `✦ AI Polish` toggle chip powered by DeepSeek (default `deepseek-flash`, customizable Base URL) or any OpenAI-compatible API, with 3 built-in styles + unlimited named custom style presets and silent fallback to raw text.
- **History Raw Text & Re-Polish**: Preserves original unpolished text alongside AI-polished output with one-click re-polishing in any style.
- **Backup Export/Import**: Full JSON export/import of settings, ASR & AI Polish keys/styles, hotwords, and merged history (excluding machine-bound autostart & LAN/Bluetooth pairing).

---

## [1.0.0] - 2026-12-25

### Added
- Initial public release of TapSay for Windows (Rust + Tauri v2, native Win32/GDI+ overlay, Stealth Clipboard Paste + SendInput/EM_REPLACESEL dual output modes, Doubao / Qwen-ASR / OpenAI-compatible backends) and Android companion app (LAN Wi-Fi + Tailscale + Classic Bluetooth RFCOMM wireless mic & Phone IME direct send).
