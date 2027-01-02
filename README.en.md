<div align="center">
  <img src="docs/icon.png" alt="TapSay" width="84" />
  <h1>TapSay</h1>
  <p><strong>Lightweight Voice Input for Windows &amp; Android Wireless Microphone</strong></p>
  <p>Speak directly with your PC microphone, or turn your Android phone into a wireless mic over LAN, Tailscale, or Classic Bluetooth.</p>
  <p>
    <a href="https://vigilancez.github.io/TapSay/"><strong>Website</strong></a> ·
    <a href="https://github.com/vigilancez/TapSay/releases/latest"><strong>Download v2.1.0</strong></a> ·
    <a href="README.md">简体中文</a> | <strong>English</strong>
  </p>
</div>

<p align="center">
  <img src="docs/desktop.png" alt="TapSay Windows Desktop" width="66%" />
  &nbsp;&nbsp;
  <img src="docs/mobile.png" alt="TapSay Android App" width="23%" />
</p>
<p align="center">
  <img src="docs/overlay.png" alt="TapSay Multi-Line Floating Overlay" width="58%" />
</p>

## Features

- **Dual Output Modes &amp; Smart Clipboard Restore** — Switch via slider between **Stealth Clipboard Paste** (default: skips Win+V history &amp; cloud sync, auto-restores previous **text, PNG/DIB screenshots, and copied/cut file paths**, compatible with Microsoft RDP, ToDesk, Sunlogin, RustDesk, VMware, etc.) and **SendInput Typing** (`SendInput` + native `EM_REPLACESEL` in Win11 Notepad, zero clipboard touch, natively works with Microsoft RDP).
- **Five ASR Backends** — Switch freely between **Doubao** (Volcengine Seed-ASR 2.0 streaming / high-accuracy with dual-pass refinement &amp; DDC, default), **Qwen** (Alibaba DashScope Qwen 3.1 Voice Message / Qwen 4 / Qwen 3.1 streaming across all 6 regions), **Gemini Live** (`gemini-transcribe-live-1`), **Deepgram** (`Nova-3` multilingual / `Nova-2`), and **OpenAI-Compatible** (one-click presets for Groq, OpenAI, or local whisper.cpp / FunASR). Each stores credentials independently and forwards custom hotwords automatically.
- **Multi-Line Floating Capsule &amp; Personalization** — Pure native Win32 layered window (zero resident Chromium) that wraps long live captions and smoothly expands upward up to 5 lines (`170–560 px`, with soft top-edge fade). The dedicated **Personalization** tab offers **5 layouts** (Left / Right / Bottom / Top / Header) × **6 logarithmic dBFS visualizers** (Waveform, RGB / Mono / Center-Symmetric Meters, and height-adaptive Vertical RGB / Mono Meters) with persistent on-screen live preview—click-through and never steals focus.
- **Independent Trigger Modes &amp; Peripherals-Only Mode** — Keyboard primary key, dedicated AI key, and Hardware Deck each independently support **Hold to Talk** (default, ignores `<250 ms` accidental bumps), **Click to Toggle**, and **Hybrid**. Disable keyboard keys to run in zero-hotkey **Peripherals-Only Mode**. Built-in lazy cloud connect + 5 s mid-pause keepalive + 30 s continuous-silence auto-stop prevents idle timeouts and wasted billing.
- **Flexible AI Polish** — Powered by **DeepSeek** (default `deepseek-flash`) or any **OpenAI-Compatible** API, triggerable via dedicated hotkey, merged into the primary key, or peripherals-only (Phone / Deck / History). Includes 3 built-in styles + unlimited custom style buttons and falls back cleanly to raw text on timeout/error.
- **USB Hardware Deck Support (`TapSay Deck`)** — Built-in native USB Vendor HID driver bypasses keyboard hooks for 100% reliable RDP/VM triggering, with live visual mapping and RGB status LED sync in Settings (3D-printable enclosure &amp; firmware DIY files coming soon).
- **Android Companion App** — Unifies **LAN Wi-Fi** (QR pairing + mDNS + AES-256-GCM), **Tailscale**, and **Classic Bluetooth RFCOMM** under one PC button; long-press to switch channels, toggle `✦ AI Polish`, or swipe left to send text directly from your phone IME.
- **Global Network Proxy (HTTP / SOCKS5)** — Dedicated **Network** tab routes all cloud ASR, AI Polish, and update checks through HTTP or SOCKS5 proxies with one-click connectivity test while automatically bypassing loopback (`127.0.0.1` / `localhost`) for local models.
- **Remote Desktop Compat &amp; Zero-UAC Default** — Optional zero-polling `SetWinEventHook` hotkey re-topping for remote/VM windows; runs standard-user by default with bilingual installer, one-click elevation, auto-elevate toggle, and dual-mode Windows autostart.
- **Bilingual UI, Live History, Studio VU Meter &amp; Backup** — Instant dark/light &amp; ZH/EN switching, real-time history auto-refresh with live item counter (defaults to 500 items / 30 days), vertical logarithmic dBFS microphone VU meter with peak hold, one-click ASR tests, and modular backup export/import.

## Download

Get the latest binaries from [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest):

| Platform | Package | Notes |
| --- | --- | --- |
| Windows (x64) | `TapSay-2.1.0-win64-setup.exe` | Bilingual (ZH/EN) installer with Start Menu / Desktop shortcuts |
| Windows (x64) | `TapSay-2.1.0-win64.exe` | Single-file portable executable, zero install |
| Android 8.0+ | `TapSayMic-1.3.0.apk` | Signed release APK for wireless mic & phone IME send (fully compatible with Windows v2.x) |

> **Windows SmartScreen note**: TapSay is unsigned open-source software. If Windows shows *"Windows protected your PC"* on first launch, click **More info → Run anyway** (you can verify binaries against `SHA256SUMS.txt`).

## Quick Start

1. Launch **TapSay** on Windows and enter your API key (Doubao, Qwen, or a local OpenAI-compatible server) in **Settings → ASR**.
2. Hold `Right Alt` anywhere to speak, then release to insert text right at your cursor.
3. *(Optional)* Enable **Phone Mic** (LAN / Tailscale or Bluetooth) in Settings and pair with the Android app.

## Tech Stack & Docs

Built natively with **Rust + Tauri v2** (Windows) and **Kotlin + Jetpack Compose** (Android).

- Setup guide (API keys & local models): [docs/setup-guide.md](docs/setup-guide.md)
- License: [MIT](LICENSE)

---

<p align="center">Built with Google Antigravity &amp; Gemini</p>
