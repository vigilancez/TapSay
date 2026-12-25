# TapSay

🌐 **官网与下载**：https://vigilancez.github.io/TapSay/ · 📦 **Releases**：https://github.com/vigilancez/TapSay/releases

按住一个键说话，文字直接出现在光标处。支持**隐身剪贴板粘贴**（默认，不进 Win+V 历史与云同步，完美兼容 RDP 远程桌面）和**模拟键盘输入**（`SendInput` + `EM_REPLACESEL`）双模式切换；Windows 可单机使用，也能把安卓手机通过**局域网 / Tailscale / 蓝牙**当成无线麦克风，或直接用手机输入法发文字上屏。

设计与决策见 [tapsay_design.md](tapsay_design.md)。

```
┌─────────────┐  局域网/Tailscale(加密)  ┌──────────────────────────────────────────┐
│ 安卓 App     │ ───── 或 蓝牙 RFCOMM ──► │ Windows（Rust + Tauri，常驻后台）          │
│ 麦克风/输入法 │                         │  热键 → 录音 → 流式语音识别 → 悬浮条       │
└─────────────┘                         │                → 后处理 → 上屏           │
                                        └──────────────────────────────────────────┘
```

## 现在能做什么

| 功能 | 状态 |
| --- | --- |
| 全局触发键（默认右 Alt，可在设置里改任意键） | 已实现，已实测 |
| 按住说话 / 轻点锁定两种模式 | 已实现，已实测 |
| 录音中按 Esc 取消 | 已实现，已实测 |
| 悬浮条实时显示识别文字（屏幕底部居中、不抢焦点、鼠标穿透） | 已实现，已实测 |
| 双上屏模式：隐身剪贴板粘贴（默认，兼容 RDP，可调自动恢复延迟）与模拟键盘（`SendInput` + `EM_REPLACESEL`） | 已实现，已实测 |
| 三套识别服务：豆包（火山引擎）、千问（qwen-audio-3.1-asr-flash-streaming）、本地/其他（OpenAI 兼容） | 已实现，均实测 |
| 托盘图标、设置窗口（默认打开识别历史，关掉即销毁） | 已实现，已实测 |
| 设置窗口无边框自绘标题栏（26px 图标 + 最小化/最大化/关闭，拖动、双击最大化、四边缩放） | 已实现，已实测 |
| 识别历史 / 自定义热词 / 标点替换为空格 / 去掉句末句号 | 已实现，已实测 |
| 数据备份导出与导入（应用设置、AI 服务密钥、热词、历史，排除本机网络/蓝牙配置） | 已实现，已实测 |
| 开机自启（计划任务，最高权限，不弹 UAC） | 已实现，已实测 |
| 手机麦克风多通道连接：局域网 / Tailscale（HMAC-SHA256 + AES-256-GCM 加密 + mDNS）与经典蓝牙 RFCOMM（免扫码） | 已实现，真机联调通过 |
| 安卓 App：同机多通道统一管理（长按切通道）、自定义别名、手机输入法直发上屏（左右滑动切换）、竖屏扫码 | 已实现，真机联调通过 |
| 明亮 / 暗色主题（两端，跟随系统或强制） | 已实现，已实测 |
| 管理员权限清单（release 构建声明 `requireAdministrator`） | 已实现，已实测 |

## 目录

```
windows/
  src-tauri/          Rust 后台（Tauri v2）
    src/main.rs       启动、托盘、窗口、事件循环
    src/engine.rs     唯一的听写状态机（谁在录音、什么时候上屏）
    src/asr.rs        豆包流式识别 v3 二进制协议
    src/asr_qwen.rs   千问 Qwen-Audio-ASR-Streaming（DashScope inference 协议）
    src/asr_openai.rs 本地/其他：OpenAI /v1/audio/transcriptions（整段上传）
    src/audio.rs      cpal 采集 + 重采样到 16 kHz 单声道
    src/hotkey.rs     低级键盘钩子（吞掉触发键 / Esc）
    src/typer.rs      SendInput + KEYEVENTF_UNICODE 上屏
    src/overlay.rs    悬浮条窗口
    src/lan.rs        局域网麦克风服务（配对 + 加密 + mDNS）
    src/config.rs     配置持久化（%APPDATA%\TapSay\config.json）
    src/history.rs    识别历史
    src/autostart.rs  计划任务开机自启
  ui/                 设置页与悬浮条（纯静态 HTML/CSS/JS，无构建步骤）
  tools/              图标生成、端到端冒烟测试
android/              安卓 App（Kotlin + Compose）
docs/                 协议说明
```

## 构建与运行（Windows）

需要 Rust 1.77+ 与 MSVC 工具链。不需要 Node/pnpm —— 前端是静态文件，由 Tauri 直接打包进去。

```powershell
cd windows\src-tauri
cargo build --release
# 产物：target\release\tapsay.exe
```

- `cargo build`（debug）产出的是 **asInvoker** 版本，方便从普通终端启动调试。
- `cargo build --release` 会把 `app.manifest` 编进 exe，声明 `requireAdministrator`——双击就要 UAC，这样才能往管理员窗口里打字。
- 需要安装包（NSIS）时才需要 Tauri CLI：`cargo install tauri-cli --version "^2"` 然后 `cargo tauri build`。当前发布形态是**绿色便携 zip**，不依赖 CLI。

## 打包发布

一次性产出四份产物（版本号统一在 `windows/src-tauri/Cargo.toml`、`tauri.conf.json`、`android/app/build.gradle.kts` 与 `windows/installer/tapsay.iss`）：

```powershell
# Windows：单文件绿色版 + Inno Setup 安装版
cd windows\src-tauri
cargo build --release
# 1) 单文件版：copy target\release\tapsay.exe -> dist\TapSay-<版本>-win64.exe
# 2) 安装版：ISCC.exe windows\installer\tapsay.iss -> dist\TapSay-<版本>-win64-setup.exe

# Android：签名的 release APK
cd android
gradle assembleRelease        # 产物 app\build\outputs\apk\release\app-release.apk -> dist\TapSayMic-<版本>.apk
```

发布目录 `dist/`（已 gitignore）里放安装版 exe、单文件 exe、APK 和 `SHA256SUMS.txt`。

**APK 签名**：`android/keystore/tapsay-release.jks` + `android/keystore.properties`（两者都不进版本库）。
**务必单独备份 keystore 和密码**——丢了就无法再给已安装的用户做覆盖升级，只能卸载重装。debug 包和 release 包签名不同，从 debug 换到 release 需要先卸载旧包（配对信息会丢，需要重新扫码）。

首次启动会因为没有配置而自动打开设置页。设置 → 识别服务里有三家，随时切换、各自保留凭证：

| 供应商 | 需要填 | 特点 |
| --- | --- | --- |
| 豆包（火山引擎） | API Key、资源 ID（时长版 `volc.seedasr.sauc.duration`／并发版 `volc.seedasr.sauc.concurrent`） | 流式，边录边出字 |
| 千问（阿里云百炼） | API Key，以及「高级选项」里的**工作区 ID** | `qwen-audio-3.1-asr-flash-streaming`，实时流式，按句返回；高级里可设 VAD 模型 / 断句静音 / 语种提示 / 保留方言 |
| 本地 / 其他 | Base URL（如 `http://127.0.0.1:8080/v1`），可选 API Key、模型名 | OpenAI `/v1/audio/transcriptions`，整段上传，没有实时字幕 |

千问的接口域名是 `{工作区}.{区域}.maas.aliyuncs.com`，所以工作区 ID 必填；区域默认华北2（北京），也可选新加坡、德国（法兰克福）。
模型默认 `qwen-audio-3.1-asr-flash-streaming`，走 DashScope 的 `/api-ws/v1/inference` 协议（`run-task` → 二进制音频 → `finish-task`）。

## 用法

| 操作 | 效果 |
| --- | --- |
| 按住触发键说话，松开 | 上屏 |
| 轻点触发键（< 300 ms） | 锁定录音，悬浮条提示「已锁定」；再按一次结束并上屏 |
| 录音中按 Esc | 取消，不上屏 |
| 左键单击托盘图标 | 打开设置 |
| 设置窗口标题栏右侧的三态按钮 | 切换主题：跟随系统 → 明亮 → 暗色，立即生效并记住（设置窗口与悬浮条一起变） |

悬浮条固定在**当前焦点窗口所在显示器**的工作区底部居中，鼠标穿透、不抢焦点、不出现在 Alt-Tab（窗口本身用原生 `ShowWindow(SW_SHOWNOACTIVATE)` 显示，圆角交给 Windows 11 的 DWM）。录音时显示实时识别结果，上屏完成后自动收起。

## 手机当无线麦克风

设置 → 手机麦克风 → 勾选启用，用安卓 App 扫码（在手机端「设置 → 配对」里）。手机和电脑需在同一局域网。

- 配对密钥是二维码里携带的 32 字节随机串，扫码即完成带外交换；
- 握手用 HMAC-SHA256 证明持有密钥，音频帧用 AES-256-GCM 加密（计数器 nonce，拒绝重放）；
- **广播地址**：页面上有个下拉，默认「自动」（优先 192.168/10/172.16 这类局域网地址）；也可以手动选某块网卡的地址，
  包括 Tailscale 的 `100.64/10`。二维码里的 host 和 mDNS 广播都跟着这个选择走，保存后立即重新注册。
  选 Tailscale 地址时，**手机必须登录同一个 tailnet**，而且需要重新扫码（mDNS 是局域网多播，过不了 tailnet）。
- 电脑通过 mDNS 广播 `_tapsay._tcp`；手机先用扫码地址直连，连不上才用 mDNS 兜底，两次都失败会停下并显示原因；
- 两端同时触发时先开始的优先，另一方会被忽略并在悬浮条提示。

协议细节见 [docs/protocol.md](docs/protocol.md)。

## 数据与隐私

- 配置、历史、日志都在 `%APPDATA%\TapSay\`（config.json / history.json / tapsay.log）。
- 音频只在你按下触发键到松开之间采集，直接送识别服务，本地不落盘。
- 默认剪贴板粘贴模式写入时会附加 Windows 隐私标记（不进 Win+V 历史与云同步），粘贴后按设定延迟自动恢复原文本；也可随时切到纯模拟键盘模式（完全不碰剪贴板）。
- 配对密钥仅在本机与已配对的手机之间使用；数据备份导出时自动排除本机网络/蓝牙连接与配对密钥。

## 端到端冒烟测试

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File windows\tools\e2e.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File windows\tools\e2e.ps1 -Shots   # 另存截图
```

它会写一份指向**本地桩服务**（`tools/stub_asr.ps1`，OpenAI 兼容、固定返回一句话）的配置、启动 debug 版、
用一个临时文本框当「当前焦点应用」，依次验证：按住说话、轻点锁定、Esc 取消，最后打印 PASS/FAIL。
不需要任何云端凭证。

几个已知的测试环境约束：

- 只有 **debug 版**接受注入的按键（release 版会忽略 `LLKHF_INJECTED`，避免自己的输入重触发录音），所以脚本跑的是 debug 产物。
- 如果系统里还有别的全局键盘钩子程序（例如同样常驻的 SayIt、某些键盘增强工具），它们可能吞掉注入的按键，脚本会表现为「没反应」。先退出这类程序再跑。
- 不要在 4K 屏上默认截图：全屏截图要几秒，会把「按下 → 松开」的时序拉长。`-Shots` 只在需要留证据时用。
- 脚本会抢一次前台焦点；抢不到时会直接报错退出，不会把文字打进随机窗口。

## 已知限制

- 只支持火山引擎新控制台的 **API Key** 认证；旧控制台的 App ID + Access Token 已移除。
- 首版暂不支持内置离线 ASR 模型、AI 润色与多语种自动切换（可通过「本地 / 其他」接入任意 OpenAI 兼容识别服务）。
