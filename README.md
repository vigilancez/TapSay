<div align="center">
  <img src="docs/icon.png" alt="TapSay" width="84" />
  <h1>TapSay</h1>
  <p><strong>Lightweight Voice Input for Windows &amp; Android Wireless Microphone</strong></p>
  <p>Speak directly with your PC microphone, or turn your Android phone into a wireless mic over LAN, Tailscale, or Classic Bluetooth.</p>
  <p>
    <a href="https://vigilancez.github.io/TapSay/"><strong>Website</strong></a> ·
    <a href="https://github.com/vigilancez/TapSay/releases/latest"><strong>Download v1.3.0</strong></a> ·
    <strong>English</strong> | <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

<p align="center">
  <img src="docs/desktop.png" alt="TapSay Windows Desktop" width="66%" />
  &nbsp;&nbsp;
  <img src="docs/mobile.png" alt="TapSay Android App" width="23%" />
</p>

## Features

- **Dual Output Modes** — Switch via slider between **Stealth Clipboard Paste** (default, skips Win+V history & cloud sync, auto-restores original clipboard, works cleanly across **RDP Remote Desktop**) and **SendInput Typing** (`SendInput` + `EM_REPLACESEL`, zero clipboard touch).
- **Three ASR Backends** — **Doubao** (Volcengine streaming), **Qwen-ASR** (Alibaba DashScope streaming), and **Local / OpenAI-Compatible** endpoints, with independent saved credentials.
- **Push-to-Talk & Tap-to-Lock** — Hold `Right Alt` (customizable) to speak, tap to lock for long dictation, press `Esc` to cancel. Live subtitles float at the bottom of your active monitor without stealing focus.
- **Optional AI Polish (Dual Hotkey)** — Keep your primary hotkey instant, and hold a dedicated secondary key (default `Right Ctrl`) or toggle `✦ AI Polish` on Android to clean filler words and polish text via **DeepSeek** (default `deepseek-flash`, customizable Base URL) or any **OpenAI-Compatible** API. Supports 3 built-in styles + unlimited named custom style buttons, with automatic fallback to raw text on timeout/error.
- **Android Companion App** — Unifies **LAN Wi-Fi** (QR pairing + mDNS + AES-256-GCM), **Tailscale**, and **Classic Bluetooth RFCOMM** (no Wi-Fi or QR needed) under one PC button; long-press to switch channels, toggle `✦ AI Polish` on/off, or swipe left to send text directly from your phone IME.
- **Remote Desktop & VM Hotkey Compatibility** — Optional **RDP / Remote Control Compatibility** mode in **General Settings** (default off) uses zero-polling Windows `SetWinEventHook` events to seamlessly re-top the hotkey hook only when switching into RDP (`mstsc` / `msrdc`), VMware, VirtualBox, ToDesk, Sunlogin, RustDesk, AnyDesk, Parsec, etc., leaving games and everyday apps untouched.
- **Zero-UAC Default & On-Demand Elevation** — Runs as a standard user out of the box (friendly to locked-down corporate PCs) with bilingual Chinese/English installer, one-click **Restart as Administrator**, optional **Always launch as admin**, and dual-mode Windows autostart.
- **Full Bilingual UI (Chinese / English)** — Both Windows (Settings, Tray menu, native Overlay) and Android follow your system language by default and support instant switching between System / 简体中文 / English.
- **Built-in Diagnostics & Update Check** — Test Doubao / Qwen / Local ASR connectivity in one click, check microphone input with a live level meter, and check GitHub Releases for updates directly in Settings.
- **History, Post-Processing & Backup** — Refreshed desktop UI with unified SVG sidebar icons. Tray click opens straight to recognition history, preserving original unpolished text alongside AI-polished output with one-click re-polishing in any style. Includes custom hotwords, punctuation cleanup, and full export/import backup (including ASR & AI Polish keys/styles, auto-excluding machine-bound LAN/Bluetooth settings).

## Download

Get the latest binaries from [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest):

| Platform | Package | Notes |
| --- | --- | --- |
| Windows (x64) | `TapSay-1.3.0-win64-setup.exe` | Bilingual (ZH/EN) installer with Start Menu / Desktop shortcuts |
| Windows (x64) | `TapSay-1.3.0-win64.exe` | Single-file portable executable, zero install |
| Android 8.0+ | `TapSayMic-1.3.0.apk` | Signed release APK for wireless mic & phone IME send |

> **Windows SmartScreen note**: TapSay is unsigned open-source software. If Windows shows *"Windows protected your PC"* on first launch, click **More info → Run anyway** (you can verify binaries against `SHA256SUMS.txt`).

## Quick Start

1. Launch **TapSay** on Windows and enter your API key (Doubao, Qwen, or a local OpenAI-compatible server) in **Settings → ASR**.
2. Hold `Right Alt` anywhere to speak, then release to insert text right at your cursor.
3. *(Optional)* Enable **Phone Mic** (LAN / Tailscale or Bluetooth) in Settings and pair with the Android app.

## Tech Stack & Docs

Built natively with **Rust + Tauri v2** (Windows) and **Kotlin + Jetpack Compose** (Android).

- Setup guide (API keys & local models): [docs/setup-guide.md](docs/setup-guide.md)
- Architecture & design notes: [tapsay_design.md](tapsay_design.md)
- Companion protocol: [docs/protocol.md](docs/protocol.md)
- License: [MIT](LICENSE)

---

<p align="center">Built with Google Antigravity &amp; Gemini</p>
