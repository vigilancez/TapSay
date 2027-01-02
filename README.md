<div align="center">
  <img src="docs/icon.png" alt="TapSay" width="84" />
  <h1>TapSay</h1>
  <p><strong>轻量语音输入工具 · Windows 桌面端 &amp; 安卓无线麦克风</strong></p>
  <p>可用电脑端的麦克风直接输入，也可以通过局域网、Tailscale 或蓝牙把手机变成无线麦克风输入。</p>
  <p>
    <a href="https://vigilancez.github.io/TapSay/"><strong>官方网站</strong></a> ·
    <a href="https://github.com/vigilancez/TapSay/releases/latest"><strong>下载 v2.1.0</strong></a> ·
    <strong>简体中文</strong> | <a href="README.en.md">English</a>
  </p>
</div>

<p align="center">
  <img src="docs/desktop.png" alt="TapSay Windows 桌面端" width="66%" />
  &nbsp;&nbsp;
  <img src="docs/mobile.png" alt="TapSay Android 手机端" width="23%" />
</p>
<p align="center">
  <img src="docs/overlay.png" alt="TapSay 多行自适应悬浮气泡" width="58%" />
</p>

## 核心特性

- **双上屏模式 & 全能无痕剪贴板恢复**：设置页滑块一键切换 **剪贴板粘贴（默认）**（写入时标记跳过 Win+V 历史与云同步，粘贴后自动恢复原剪贴板**文字、截图 PNG/DIB 与复制/剪切的文件路径**，全面兼容微软 RDP、ToDesk、向日葵、RustDesk、VMware 等各类远控与虚拟机）与 **模拟键盘（SendInput）**（完全不碰剪贴板，本机 Win11 记事本自动走原生 `EM_REPLACESEL`，并原生兼容微软 RDP）。
- **五家识别服务自由切换**：内置 **豆包模型**（火山引擎 Seed-ASR 2.0 双向流式/高精度整句，支持二遍精修与语义顺滑，默认推荐）、**千问模型**（阿里云百炼 Qwen 3.1 语音消息 / Qwen 4 / Qwen 3.1 实时流式，覆盖全部 6 个地域）、**Gemini 实时流式**（Google AI Studio `gemini-transcribe-live-1`）、**Deepgram**（`Nova-3` 多语种 / `Nova-2`）以及 **OpenAI 兼容**（一键预设 Groq 极速 / OpenAI / 本地 whisper.cpp、FunASR 等），五家独立保存凭证且全部自动透传自定义热词。
- **多行自适应悬浮气泡 &amp;「个性化」实时预览**：原生 Win32 分层窗口（零常驻 Chromium），随实时识别文字自动换行并向上平滑展开至最多 5 行（`170~560 px`，超长柔和顶部淡出）；独立「个性化」页提供 **5 种排版**（左侧居中 / 右侧居中 / 底部居中 / 顶部居中 / 顶栏状态头）× **6 款对数 dBFS 动效**（动态声波 / 三色·单色·中心对称电平条 / 侧边竖向三色与单色电平条），切入即常驻屏幕真气泡实时预览，鼠标穿透且不抢焦点。
- **三路独立触发模式 & 零快捷键仅外设模式**：键盘主触发键、独立 AI 键与硬件控制器各自独立支持 **仅按住说话**（默认，自动过滤短于 250 ms 误碰）/ **仅点击开关** / **混合模式**；支持关闭键盘触发键进入**仅外设模式**（彻底释放键盘快捷键），并内置延迟建连 + 中途 5 秒静音保活 + 30 秒静音自动收尾，杜绝长停顿断连与无效计费。
- **AI 整理（独立 / 合并 / 仅外设三态触发）**：支持 **DeepSeek**（默认 `deepseek-flash`）与 **OpenAI 兼容** 接口，可独立快捷键、合并到主触发键或仅由手机/硬件触发；内置 3 套风格预设并支持无限自定义风格，失败或超时自动回退原文不丢字。
- **USB 硬件控制器支持（TapSay Deck）**：内置纯 USB Vendor HID 驱动（免钩子 100% 穿透 RDP 与虚拟机），设置页支持可视化实时自定义旋钮与三键映射及状态 RGB 灯效（3D 打印外壳与固件 DIY 方案持续打磨中，后续开源）。
- **安卓手机无线麦 &amp; 输入法直发**：一台电脑同时保存 **局域网 Wi-Fi**（扫码配对 + mDNS + AES-256-GCM 加密）、**Tailscale** 与 **经典蓝牙 RFCOMM**（免扫码离线可用），主屏合并为一个按钮，长按切换通道；内置 `✦ AI 整理：开/关` 开关芯片；左滑可直接用手机输入法发文字上屏。
- **全局网络代理（HTTP / SOCKS5）**：独立「网络配置」页统一管理 HTTP 与 SOCKS5 全局代理（全链路支持 WebSocket 与 HTTP、内置一键测试代理、自动绕过 `127.0.0.1` / `localhost` 本地模型）。
- **远程桌面热键兼容 &amp; 默认免 UAC 启动**：提供按需开启的 **远程桌面与远控兼容** 模式（`SetWinEventHook` 零轮询事件驱动，仅切入主流远控/虚拟机窗口时置顶热键）；默认普通权限免 UAC 启动，可在「常规设置」一键提权或开启自动管理员启动与双模式开机自启。
- **双端中英文切换、实时历史、竖向电平表与数据备份**：设置页支持暗色/明亮快捷切换、中英文热切换、识别历史实时自动刷新与条数统计（默认保留 500 条 / 30 天）、竖向专业 dBFS 麦克风电平表、一键测试识别服务连通，以及模块化的设置/密钥/热词/历史导入导出。

## 下载

前往 [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest) 获取最新版本：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows (64 位) | `TapSay-2.1.0-win64-setup.exe` | 中英文自适应安装版（支持开始菜单/桌面快捷方式与卸载） |
| Windows (64 位) | `TapSay-2.1.0-win64.exe` | 单文件绿色版，无需安装双击即用 |
| Android 8.0+ | `TapSayMic-1.3.0.apk` | 签名 Release 版，无线麦克风与手机输入法直发（与 Windows v2.x 协议完全兼容） |

> **Windows SmartScreen 提示**：TapSay 为开源免费软件，尚未购买商业代码签名证书。首次运行若弹出「Windows 已保护你的电脑」，点击 **更多信息 → 仍要运行** 即可（也可对照 `SHA256SUMS.txt` 校验文件完整性）。

## 快速上手

1. 运行 Windows 端 **TapSay**，在「识别服务」中填入豆包、千问或本地 OpenAI 兼容服务的 API Key。
2. 在任意软件中按住右 `Alt` 说话，松开后文字直接落到光标处。
3. *（可选）* 在「手机麦克风」中开启网络连接或蓝牙，使用安卓端扫码或系统蓝牙配对即可开用。

## 技术栈与文档

Windows 端基于 **Rust + Tauri v2** 原生构建，Android 端基于 **Kotlin + Jetpack Compose** 构建。

- 识别服务与 AI 整理配置教程：[docs/setup-guide.md](docs/setup-guide.md)
- 开源协议：[MIT License](LICENSE)

---

<p align="center">由 Google Antigravity &amp; Gemini 协助构建</p>
