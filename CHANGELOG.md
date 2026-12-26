# Changelog

All notable changes to **TapSay** are documented in this file.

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
