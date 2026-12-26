<div align="center">
  <img src="docs/icon.png" alt="TapSay" width="84" />
  <h1>TapSay</h1>
  <p><strong>轻量语音输入工具 · Windows 桌面端 &amp; 安卓无线麦克风</strong></p>
  <p>可用电脑端的麦克风直接输入，也可以通过局域网、Tailscale 或蓝牙把手机变成无线麦克风输入。</p>
  <p>
    <a href="https://vigilancez.github.io/TapSay/"><strong>官方网站</strong></a> ·
    <a href="https://github.com/vigilancez/TapSay/releases/latest"><strong>下载 v1.3.0</strong></a> ·
    <a href="README.md">English</a> | <strong>简体中文</strong>
  </p>
</div>

<p align="center">
  <img src="docs/desktop.png" alt="TapSay Windows 桌面端" width="66%" />
  &nbsp;&nbsp;
  <img src="docs/mobile.png" alt="TapSay Android 手机端" width="23%" />
</p>

## 核心特性

- **双上屏模式**：设置页滑块一键切换 **剪贴板粘贴（默认）**（写入时标记不进 Win+V 历史与云同步，粘贴后按设定延迟恢复原文本，完美兼容 **RDP 远程桌面**）与 **模拟键盘（SendInput）**（完全不碰剪贴板，本地记事本自动走 `EM_REPLACESEL`）。
- **三套识别服务**：支持 **豆包流式识别**（火山引擎）、**千问 Qwen-ASR**（阿里云百炼流式）以及 **本地 / OpenAI 兼容** 接口，各自独立保存凭证。
- **按住说话 / 轻点锁定**：默认右 `Alt` 触发（可自定义任意键），轻点锁定长段口述，按 `Esc` 取消；悬浮条实时显示字幕，不抢焦点且鼠标穿透。
- **AI 整理（独立双触发键）**：主触发键保持零延迟秒上屏；按专用 AI 触发键（默认 `右 Ctrl`）或打开手机端 `✦ AI 整理：开` 即可经 **DeepSeek**（默认 `deepseek-flash`，可改 Base URL）或 **OpenAI 兼容**模型去口头禅、纠错润色，内置 3 套风格预设并支持添加多个可命名自定义风格按钮，失败或超时自动回退原文不丢字。
- **安卓手机无线麦 &amp; 输入法直发**：一台电脑同时保存 **局域网 Wi-Fi**（扫码配对 + mDNS + AES-256-GCM 加密）、**Tailscale** 与 **经典蓝牙 RFCOMM**（免扫码离线可用），主屏合并为一个按钮，长按切换通道；内置 `✦ AI 整理：开/关` 开关芯片；左滑可直接用手机输入法发文字上屏。
- **远程桌面与远控热键兼容**：在「常规设置」提供按需开启的 **远程桌面与远控兼容** 模式（默认关闭），基于 Windows 原生 `SetWinEventHook` 零轮询事件驱动，仅在切入 RDP（`mstsc` / `msrdc`）、mRemoteNG、VMware、VirtualBox、ToDesk、向日葵、RustDesk、AnyDesk、Parsec 等 20 余款远程/虚拟机窗口时自动无缝置顶热键监听，完全不干扰日常软件与游戏。
- **默认免 UAC 启动与按需提权**：Windows 端与自动适配系统语言的中英文安装向导默认以普通权限运行（兼容公司受限电脑），可在「常规设置」一键 **以管理员身份重启**、勾选 **默认以管理员身份启动**，并支持普通权限 / 管理员双模式开机自启。
- **双端完整中英文切换**：Windows（设置页、托盘菜单、原生悬浮条）与 Android 均默认跟随系统语言，支持在设置内一键热切换「跟随系统 / 简体中文 / English」。
- **内置连通自检与检查更新**：支持一键测试豆包/千问/本地识别服务连通与鉴权、麦克风实时音量电平条自检，以及「关于」页手动检查 GitHub Releases 新版本。
- **全新精致界面、历史重整与备份**：升级统一线性 SVG 侧栏图标与层次卡片布局；点击托盘默认直达识别历史，AI 整理记录自动保留原始未整理文本，支持展开查看/上屏原文并随时切换任意风格重新整理；内置自定义热词、标点处理，支持一键导出/导入设置、识别与 AI 整理密钥及自定义风格（自动排除本机网络与蓝牙配置）。

## 下载

前往 [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest) 获取最新版本：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows (64 位) | `TapSay-1.3.0-win64-setup.exe` | 中英文自适应安装版（支持开始菜单/桌面快捷方式与卸载） |
| Windows (64 位) | `TapSay-1.3.0-win64.exe` | 单文件绿色版，无需安装双击即用 |
| Android 8.0+ | `TapSayMic-1.3.0.apk` | 签名 Release 版，无线麦克风与手机输入法直发 |

> **Windows SmartScreen 提示**：TapSay 为开源免费软件，尚未购买商业代码签名证书。首次运行若弹出「Windows 已保护你的电脑」，点击 **更多信息 → 仍要运行** 即可（也可对照 `SHA256SUMS.txt` 校验文件完整性）。

## 快速上手

1. 运行 Windows 端 **TapSay**，在「识别服务」中填入豆包、千问或本地 OpenAI 兼容服务的 API Key。
2. 在任意软件中按住右 `Alt` 说话，松开后文字直接落到光标处。
3. *（可选）* 在「手机麦克风」中开启网络连接或蓝牙，使用安卓端扫码或系统蓝牙配对即可开用。

## 技术栈与文档

Windows 端基于 **Rust + Tauri v2** 原生构建，Android 端基于 **Kotlin + Jetpack Compose** 构建。

- 识别服务与 AI 整理配置教程：[docs/setup-guide.md](docs/setup-guide.md)
- 架构与设计文档：[tapsay_design.md](tapsay_design.md)
- 手机通信协议：[docs/protocol.md](docs/protocol.md)
- 开源协议：[MIT License](LICENSE)

---

<p align="center">由 Google Antigravity &amp; Gemini 协助构建</p>
