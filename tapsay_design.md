# TapSay 设计共识

> 一句话：参考 SayIt 的语音输入法，支持**无痕剪贴板粘贴（默认）与模拟键盘输入双模式切换**；Windows 可以单独用，也能把安卓手机当无线麦克风或用手机自带输入法直发文字上屏。
>
> 当前版本 **1.0.0**：Windows 便携 zip + 安卓签名 APK，两端都已实测可用。

## 已确定的决策

| # | 问题 | 决定 |
|---|------|------|
| 1 | 起步方式 | 从头自己写，只参考 SayIt 的思路，**不拷它的代码** |
| 2 | Windows 技术栈 | **Rust + Tauri 2**；设置窗口关掉就销毁，日常打开默认第一屏为「识别历史」（首次未配置 API Key 时定位到「识别服务」），平时只有 Rust 后台常驻 |
| 3 | 安卓技术栈 | **Kotlin + Jetpack Compose**（AGP 9 / Kotlin 2.2 / compileSdk 35，minSdk 26），桌面应用名 `TapSay` |
| 4 | 识别服务 | **三家可切**：豆包（火山引擎，流式）、千问（`qwen-audio-3.1-asr-flash-streaming`，DashScope inference 协议）、本地/其他（OpenAI 兼容，整段上传）；各家凭证独立保存 |
| 5 | 上屏方式 | **剪贴板粘贴（默认） / 模拟键盘（`SendInput + KEYEVENTF_UNICODE` + Win11 记事本 `EM_REPLACESEL` 直插）双模式切换**；剪贴板模式带 Win+V 防污染标记与可调恢复延迟（默认 200 ms，0 = 不恢复），兼容 RDP 远程桌面 |
| 6 | 上屏时机 | 悬浮条实时显示识别中的文字，**说完后一次性打到光标处**；有实时结果的供应商边录边出字 |
| 7 | 触发方式 | 按住说话 + 轻点锁定，默认右 Alt，热键可自定义；录音中 Esc 取消 |
| 8 | 手机端分工 | **无线麦克风 + 手机输入法文字直发**：既可推 16 kHz PCM 给电脑云端识别，也可左滑到文字页用手机自带输入法直发原文上屏（无需云端 ASR） |
| 9 | 连接方式 | **局域网 / Tailscale / 经典蓝牙（RFCOMM 免扫码）三通道**：网络走 HMAC + AES-256-GCM，蓝牙信任系统已配对设备 |
| 10 | 多台电脑 | 手机按「一台电脑一个条目」统一管理多通道，支持自定义别名与主屏显示开关；**单活**，短按切电脑、长按切通道，回前台仅重连当前选中电脑与通道 |
| 11 | 手机端操作 | 左右滑动双页（左页大按钮按住/锁定/上滑取消，右页整屏输入框 + 清空/上屏）、屏幕常亮、设置页（我的电脑 / 蓝牙设备 / 外观 / 关于） |
| 12 | 数据备份 | Windows 设置页独立「数据备份」标签页，支持勾选导出/导入应用设置、API Key、热词、识别历史（历史合并去重），排除单机绑定项 |
| 13 | 主题 | 两端都支持**暗色 / 明亮**二态切换（默认暗色，已移除跟随系统）；暗色是纯黑灰（无蓝色调、无渐变） |
| 14 | 管理员窗口 | **release 版默认管理员**（清单 `requireAdministrator`）；开机自启走“最高权限”计划任务，不弹 UAC |
| 15 | 发布形态 | 绿色便携 zip（不装服务、不写注册表）；安卓用自签名 release keystore |
| 16 | 用途 | 自用为主，以后可能在 GitHub 开源 |

## 架构

```mermaid
flowchart LR
  subgraph Phone["安卓 App（TapSay）"]
    BTN["左页：大按钮 / 上滑取消"] --> MIC["16 kHz PCM"]
    IME["右页：手机输入法直发"] --> TXT["UTF-8 文本"]
    DEV["多通道设备按钮（短按切机 / 长按切通道）"] -.-> MIC
  end
  subgraph PC["Windows（Rust + Tauri）"]
    HK["全局热键 LL hook"] --> ENG["engine 状态机"]
    AC["电脑麦克风"] --> ENG
    WS["网络桥<br/>mDNS + HMAC + AES-GCM"] --> ENG
    BT["蓝牙桥<br/>Winsock AF_BTH RFCOMM"] --> ENG
    ENG --> ASR["识别适配层<br/>doubao / qwen / openai"]
    ASR --> OV["悬浮条（实时文字）"]
    ENG --> PP["后处理<br/>标点替换 / 去句号 / 热词"]
    PP --> TYPE["typer：无痕剪贴板 / SendInput"]
    PP --> HIST["识别历史"]
    THEME["theme 模块"] -.-> OV
    THEME -.-> SET["设置窗口"]
  end
  MIC -- "局域网/Tailscale 或蓝牙" --> WS
  MIC -- "RFCOMM" --> BT
  TXT -- "KIND_TEXT 原文直发" --> WS
  TXT -- "KIND_TEXT 原文直发" --> BT
  TYPE --> APP["当前光标所在窗口"]
```

关键点：**engine 是唯一的听写状态机**，谁在录音、什么时候上屏、被谁触发，全在 `engine.rs` 里决定；麦克风和手机只是两个音频来源。

## 模块划分

**Windows（`windows/src-tauri/src/`）**

| 文件 | 职责 |
| --- | --- |
| `main.rs` | 启动、托盘、窗口创建、单实例 |
| `engine.rs` | 听写状态机（Idle / Recording / Finishing，Owner: Pc / Phone） |
| `asr.rs` | 豆包流式 v3 二进制协议（gzip + JSON + PCM 帧） |
| `asr_qwen.rs` | 千问 Qwen-Audio-ASR-Streaming：`run-task` / 二进制音频 / `finish-task`，按句返回 |
| `asr_openai.rs` | 本地/其他：WAV + multipart → `/v1/audio/transcriptions` |
| `audio.rs` | cpal 异步非阻塞采集、优先原生 16 kHz 协商 + 16-tap Hann 窗 Sinc 抗混叠重采样 |
| `hotkey.rs` | `WH_KEYBOARD_LL` 全局钩子，吞掉触发键与 Esc（回调内零 I/O，日志移至引擎异步任务）；支持「远程桌面与远控兼容」（`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 零轮询事件驱动，仅在切入内置远程/虚拟机窗口时无缝重挂置顶，默认关闭） |
| `typer.rs` | 双模式上屏：默认无痕剪贴板粘贴（防 Win+V 历史污染 + 可调恢复延迟），可选 `SendInput` + `KEYEVENTF_UNICODE` / `RichEditD2DPT` `EM_REPLACESEL` 直插 |
| `overlay.rs` | 原生 Win32 + GDI+ 双缓冲自绘悬浮条（无常驻 WebView2，不抢焦点、鼠标穿透） |
| `lan.rs` | 网络桥（局域网 / Tailscale）：配对、HMAC 握手、AES-256-GCM（单连接复用 cipher）、mDNS、广播地址选择、`KIND_TEXT` 直发 |
| `bt.rs` | 经典蓝牙桥（Winsock2 `AF_BTH` RFCOMM + SDP 注册）：免扫码、独立开关、支持 PCM 与 `KIND_TEXT` 直发 |
| `backup.rs` | 数据导出/导入（JSON 备份、原生 Win32 文件对话框、排除单机绑定项） |
| `theme.rs` | 主题解析（`dark` / `light`）+ 推送给设置窗口与原生悬浮条 + 标题栏配色 |
| `settings_window.rs` | 设置窗口的按需创建/销毁（预设主题背景色 + 隐藏启动，首帧渲染后显示，消除白屏闪烁） |
| `commands.rs` | 前端可调的 Tauri 命令（状态快照、保存配置、识别服务连通测试、麦克风实时电平测试、GitHub 检查更新、备份导出/导入、预览、打开链接…） |
| `config.rs` / `history.rs` / `autostart.rs` / `log.rs` / `winx.rs` / `state.rs` | 配置、历史（含导入合并去重）、计划任务、日志、Win32 封装、共享状态 |

**安卓（`android/app/src/main/java/com/tapsay/mic/`）**

| 文件 | 职责 |
| --- | --- |
| `MainActivity.kt` | 入口、屏幕常亮、按主题套 `TapSayTheme` |
| `MainViewModel.kt` | 统一多通道连接状态机、录音、手机文字直发、多设备管理、重连策略 |
| `TapSayClient.kt` | WebSocket（局域网 / Tailscale）、HMAC 认证、AES-GCM 分帧、音频与 `KIND_TEXT` 发送 |
| `BluetoothTapSayClient.kt` | 经典蓝牙 RFCOMM 客户端、系统已配对设备列表读取、音频与 `KIND_TEXT` 发送 |
| `Devices.kt` | 多通道电脑持久化（`lanHost` / `tailscaleHost` / `btAddress` / `alias` / `preferredChannel` / `showOnHome`）与旧格式自动迁移 |
| `PairingStore.kt` | 二维码解析、密钥编解码 |
| `AudioCapture.kt` | `AudioRecord` 16 kHz 单声道 + RMS |
| `NsdDiscovery.kt` | mDNS 浏览 `_tapsay._tcp.` |
| `UiPrefs.kt` | 主题偏好（暗色 / 明亮，默认暗色） |
| `ui/MainScreen.kt` | 左右滑动双页主界面（语音页 / 文字直发页）、圆角方形设备栏（短按切机 / 长按切通道）、通道矢量小图标、设置页 |

## 识别适配层

三家实现同一个契约：`AsrEvent { Partial, Final, Error }`，由 engine 按 `config.asr.provider` 分发。

| 供应商 | 协议 | 特点 |
| --- | --- | --- |
| 豆包 | `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async`，`X-Api-Key` + `X-Api-Resource-Id` | 流式，有中间结果；资源 ID 决定计费套餐（`volc.seedasr.sauc.duration` / `…concurrent`） |
| 千问 | 工作区留空时走通用网关 `wss://dashscope.aliyuncs.com/api-ws/v1/inference`（国际区 `dashscope-intl`），填了工作区 ID 走 `wss://{workspace}.{region}.maas.aliyuncs.com/api-ws/v1/inference` | `run-task` → `task-started` → 二进制 PCM → `finish-task` → `task-finished`；按句返回 `sentence.text` / `sentence_end`；可配 `language_hints`、`vad_model`（默认 `near_meeting_16k`）、`max_sentence_silence`（默认 800）、`keep_dialect`、`vocabulary`（热词自动套用） |
| 本地/其他 | `POST {base}/audio/transcriptions`（multipart：file/model/language） | 整段上传，**没有实时字幕**；悬浮条在录音期间只显示「录音中」 |

配置模型：`AsrConfig { provider, doubao{}, qwen{}, openai{} }`，各家独立保存；旧版扁平的 `api_key/resource_id/endpoint` 在加载时自动迁移进 `doubao`。

## 上屏模块的关键细节（核心）

- 用 `SendInput` + `KEYEVENTF_UNICODE`（`VK_PACKET`）：任何汉字、emoji 都按 UTF-16 码元发送，**不经过当前输入法，也不碰剪贴板**。
- 先等**所有修饰键（Ctrl / Alt / Shift / Win）都松开**再开始打字（每 5 ms 轮询），否则文字会被当成快捷键。
- **统一逐字发送 + 2 ms 间隔**（UTF-16 代理对保持成对原子发送）：规避 Win11 新版记事本（WinUI 3 + `RichEditD2DPT`）在批量 `SendInput` 突发注入时，后续事件覆盖 `VK_PACKET` 字符槽位导致重复字的问题，同时兼容 Electron / Java 等慢速输入队列。
- **RichEditD2DPT 原生 `EM_REPLACESEL` 直插（设置可开关，默认开启）**：Win11 新版记事本等系统应用使用的 `RichEditD2DPT` 控件在英文键盘布局下收到 `SendInput` 的 `WM_CHAR` 汉字会渲染成方格子；开启 `richedit_direct_insert` 后，直接按焦点子窗口类名匹配 `RichEditD2DPT`（无需打开进程句柄），改用 `SendMessageTimeoutW(..., EM_REPLACESEL, 1, text)` 直接插入光标处（不闪输入法、绝不碰剪贴板、瞬时上屏且支持 `Ctrl+Z` 撤销）；非 `RichEditD2DPT` 控件自动走逐字 `SendInput`。
- **默认剪贴板粘贴模式（`output_mode = "clipboard"`，默认）**：在设置页通过双端滑动胶囊条切换（左：剪贴板粘贴默认 / 右：模拟键盘 SendInput），兼容本机与 RDP 远程桌面记事本等易出方格子的场景。写入前按需备份原剪贴板纯文本，写入时附带 `ExcludeClipboardContentFromMonitorProcessing`、`CanIncludeInClipboardHistory = 0`、`CanUploadToCloudClipboard = 0` 标记避免污染 Win+V 历史与云剪贴板，等待 120 ms 让 RDP 剪贴板重定向同步后发送 `Ctrl+V`；随后按可调的 `clipboard_restore_delay_ms`（0–2000 ms，步长 50 ms，默认 200 ms；0 表示不恢复）延迟检查剪贴板序列号，若未被用户改动则自动恢复原纯文本。
- 换行符在首版直接去掉（聊天软件里回车会直接发消息）。
- 以管理员身份运行，管理员窗口里也能打字；注入的按键带 `LLKHF_INJECTED`，钩子会忽略，避免自己触发自己（debug 版例外，便于自动化测试）。

## 音频采集与静音门控

- **严格按需开麦**：绝不在后台常驻占用麦克风；`audio::start` 在独立线程异步打开设备，不阻塞引擎事件循环，与 ASR WebSocket 握手并发执行。
- **原生 16 kHz 优先 + 抗混叠重采样**：优先向音频驱动协商原生 16 kHz 流（直接透传）；不支持时走 16-tap Hann 窗 Sinc 低通抗混叠重采样（48 kHz 下延迟 ~0.16 ms，衰减带外混叠 > 25 dB），且回调内直接处理泛型采样无中间 `Vec<f32>` 堆分配。
- **端侧轻量静音门控（`SilenceGate`）**：保留 300 ms 开口前预缓冲避免首字被切，保留 1500 ms 句中自然停顿不影响云端断句，跳过超长前导/句中空白静音以节省云端计费；若整段均低于阈值，结束时自动冲刷预缓冲兜底。

## 配置与状态

`%APPDATA%\TapSay\` 下三个文件：`config.json`、`history.json`、`tapsay.log`。

`config.json` 主要字段：

| 字段 | 说明 |
| --- | --- |
| `asr.provider` + `asr.{doubao,qwen,openai}` | 三家识别服务各自的凭证与参数 |
| `hotkey_vk` / `tap_threshold_ms` | 触发键（默认 0xA5 右 Alt）/ 轻点锁定阈值（默认 300ms） |
| `punctuation_to_space` / `remove_trailing_period` | 标点替换为空格（默认开，数字内的 `.`/`:` 保护）/ 去掉句末句号 |
| `output_mode` / `clipboard_restore_delay_ms` | 上屏方式（`clipboard` 默认无痕粘贴 / `sendinput` 模拟键盘）与剪贴板恢复延迟（0–2000 ms，步长 50 ms，默认 200，0=不恢复） |
| `richedit_direct_insert` | `RichEditD2DPT` 原生 `EM_REPLACESEL` 直插兼容开关（默认开，模拟键盘模式下生效） |
| `hotwords` | 热词（目前只对豆包生效） |
| `autostart` / `run_as_admin` / `rdp_hotkey_compat` | 开机自启、默认以管理员身份启动（自动 `runas` 提权）、远程桌面与远控兼容（默认关，按需开启后切窗自动无缝重挂置顶 `WH_KEYBOARD_LL`） |
| `mic_device` / `history_limit` / `history_retention_days` | 输入设备、历史上限（默认 200）、自动清理天数（`7` / `30` / `0` 不限，默认 7 天） |
| `lan_enabled` / `lan_port` / `lan_host` / `bt_enabled` | 局域网桥开关、端口（默认 47654，占用时顺延）、广播地址（空=自动）、蓝牙 RFCOMM 开关（默认关） |
| `pair_id` / `pair_secret` | 配对身份与 32 字节密钥 |
| `theme` / `language` | 主题（`dark` / `light`，默认 `dark`）与界面语言（`system` 默认跟随系统 / `zh` / `en`，设置页、托盘菜单与悬浮条同步热切换） |

### 数据导出与导入（`backup.rs`）

- 设置页左侧提供独立「数据备份」标签页，支持导出/导入 UTF-8 JSON 备份文件（`format = "tapsay-backup"`, `version = 1`），调用原生 Win32 文件对话框（`GetSaveFileNameW` / `GetOpenFileNameW`）。
- 导出提供 4 个默认全选的可勾选项：**应用设置**、**AI 服务与 API Key**、**自定义热词**、**识别历史**，并附带醒目提示「文件含 AI 服务明文密钥，请妥善保管」。
- **单机绑定项排除**：`autostart`（计划任务）及手机麦克风相关全部连接/配对项（`lan_enabled`、`lan_port`、`lan_host`、`bt_enabled`、`pair_id`、`pair_secret`）永不导出，导入时始终保留本机原值。
- 导入前展示备份文件包含的模块与条数预览确认；确认后仅覆盖文件中包含的配置模块，识别历史采用合并去重并按上限裁剪，热键与主题立即热生效。

## 悬浮条

- **原生 Win32 + GDI+ 双缓冲自绘**（`overlay.rs`），不依赖 WebView2：后台平时零 Chromium 渲染进程（常驻内存降至 ~10 MB 级别），弹出零预热延迟；隐藏时停止动画定时器（空闲 0% CPU）。
- 固定在**当前焦点窗口所在显示器**的工作区底部居中并按该显示器 DPI 缩放，鼠标穿透（`WS_EX_TRANSPARENT`）、不抢焦点（`WS_EX_NOACTIVATE` + `SW_SHOWNOACTIVATE`）、不出现在 Alt-Tab，圆角交给 Windows 11 的 DWM。
- 相位：`listening` / `thinking` / `typing` / `done` / `error` / `busy`，颜色、声波电平柱、状态点脉冲与文案随相位变化。
- 主题跟随设置页切换，暗色与设置页同一套纯黑灰。

## 局域网与蓝牙麦克风

- **网络连接（局域网 / Tailscale）**：
  - **配对**：二维码内容 `tapsay://pair?v=1&id=&h=&p=&k=`，`k` 是 base64url 的 32 字节密钥，扫码即完成带外交换。
  - **握手**：电脑发 8 字节随机 nonce，手机用 HMAC-SHA256(nonce‖pair id) 证明持有密钥；连续被拒 3 次就丢弃该配对。
  - **音频**：每帧 AES-256-GCM 封装，nonce = 计数器，重放会被拒。
  - **发现**：mDNS 广播 `_tapsay._tcp`，TXT 里带 `id`；手机先用二维码里的地址直连，连不上才用 mDNS 兜底。
- **经典蓝牙连接（RFCOMM / SPP，`bt.rs` + `BluetoothTapSayClient.kt`）**：
  - Windows 端「手机麦克风」页提供独立开关 `bt_enabled`（默认关闭），通过原生 Winsock2 `AF_BTH` (`BTHPROTO_RFCOMM`) + `WSASetServiceW` 注册自定义服务 UUID `9B4E7F21-3C8A-4D15-9E62-7A1B5C3D8E10`；与网络服务完全独立、可同时开启，共用 `engine.rs` 的 `RemoteMsg` 状态机。
  - 免扫码：直接信任已在系统蓝牙完成配对的设备（Android 端仅申请 `BLUETOOTH_CONNECT` 读取 `bondedDevices`，无需扫描与定位权限）。
  - 帧格式：4 字节大端长度前缀 + 1 字节类型（`0x00` JSON 控制消息 `ready`/`busy`，`0x01` START，`0x02` STOP，`0x03` CANCEL，`0x04` 16 kHz 16-bit LE 单声道 PCM，`0x05` 手机输入法直发 UTF-8 文本）。
  - 手机端按「一台电脑一个条目」统一管理：同一台电脑可同时保存局域网地址、Tailscale（`100.64/10` 自动归类）与绑定蓝牙（同名自动关联，也可在设置里手动绑定），每台电脑可单独控制是否显示在主屏；主屏同名电脑只显示一个按钮，短按切换电脑，长按弹出通道菜单在「局域网 / Tailscale / 蓝牙」之间切换并记住偏好。
- **手机输入法文字直发（`KIND_TEXT = 5`）**：
  - 手机端主内容区采用左右滑动双页（`HorizontalPager`）：左页保持纯净语音大按钮与电平条（底部提示「左滑或点此使用手机输入法 →」，录音中锁定横向滑动防误触），右页为撑满键盘上方全部空间的超大文本输入框 +「清空 / 上屏」按钮（切到右页自动聚焦弹出输入法，切回左页或按返回键自动收起键盘滑回语音页）。
  - 网络模式与蓝牙模式均支持 `KIND_TEXT = 5`，Windows 端收到后**无需云端 ASR**，原文直发按当前上屏模式（剪贴板粘贴 / 模拟键盘）打到光标处，并记入识别历史（来源标为「手机」）。
- **广播地址**：设置里可选「自动 / 某块网卡 / Tailscale（100.64/10）」，二维码和 mDNS 都跟着走；选 Tailscale 时手机必须登录同一 tailnet，且换地址后要重新扫码。
- **两端同时触发**：先开始的优先，另一方被忽略并在悬浮条提示。
- 默认端口 47654，被占用时自动顺延。

## 安卓端行为

- **连接与重连**：单活。回前台（解锁 / 切回 App）**只对当前选中的电脑及其当前选中的通道**尝试一次重连，绝不自动切换其他电脑或其他通道；失败即停在「连接失败」，点中间大圆按钮「点击连接」可手动重试。
- **多通道多设备**：`DeviceStore` 按一台电脑一个条目持久化（`lanHost` / `tailscaleHost` / `btAddress` / `alias` / `preferredChannel` / `showOnHome`），支持自定义设备别名（设置页保留显示默认名，主屏只显示自定义名）；主屏顶部展示勾选了「主屏显示」的圆角方形设备按钮，每枚按钮常显该设备最后一次的连接方式 14dp 矢量小图标（Wi-Fi / Tailscale 3×3 点阵 / 蓝牙），短按切换电脑，长按弹出通道菜单切换连接方式并记住偏好。
- **左右滑动双页 & 手势**：主内容区采用 `HorizontalPager`：左页为纯净大圆录音按钮（按住说话、轻点锁定、录音中向上滑过约 72dp 松开取消走 `KIND_CANCEL`，未连接时居中放大显示「点击连接」，录音中锁定横向滑动防误触），右页为撑满键盘上方空间的超大文本输入框（35% 淡色提示词 + 清空/上屏按钮，支持手机自带输入法语音或打字直发）。
- **界面**：应用桌面名称为 `TapSay`；主屏顶栏将设备按钮与设置齿轮合并到同一水平行；上方用带柔和底色与描边的圆角状态框展示「已连接 / 正在连接 / 连接失败 / 未配对」，不重复展示电脑名与冗余重连按钮；设置页采用分组标题（「设备管理 / 蓝牙设备 / 外观 / 关于」）+ 每台电脑独立卡片 + 细分割线，操作按钮均带圆角边框，扫码界面锁定竖屏。
- **主题与语言**：暗色 / 明亮二档（默认暗色），背景/卡片/边线与 Windows 端完全统一（暗色 `#1B1B1B` / `#262626` / `#333333`，明亮 `#EEF2F9` / `#FFFFFF` / `#D6DCEA`），保留蓝色大圆录音按钮与选中设备按钮；支持「跟随系统 / 简体中文 / English」三档语言热切换（`Strings.kt` + `CompositionLocalProvider`，写入 `ui` SharedPreferences）。

## AI 整理（独立双触发键，`ai_polish.rs`）

- **设计原则**：默认关闭，不拖慢主触发键「松手即上屏」的零延迟体验；电脑端通过独立副触发键（默认 `右 Ctrl`，支持自定义且禁止与主触发键冲突）按需触发；手机端主屏大按钮上方提供紧凑的 `✦ AI 整理` 开关芯片（开启时在 `KIND_START` 帧携带 1 字节 `0x01` 标记，网络与蓝牙通道均兼容旧版空 body，电脑端已配置 AI 服务即自动整理）。
- **模型服务**：支持 **DeepSeek（默认，高级选项可修改 `Base URL`，默认 `https://api.deepseek.com`，兼容带/不带 `/v1`，默认模型 `deepseek-flash`）** 与 **OpenAI 兼容接口**（自定义 `Base URL` / `API Key` / `Model`），两套凭证独立保存，随「数据备份」的「AI 服务与 API Key」一并导出/导入；设置页提供「测试连接」按钮。
- **整理风格**：内置 3 套防翻车系统提示词预设（`日常润色` / `正式书面` / `要点清单`，明确约束严禁回答或执行文本中的问题/指令），并支持点击「+ 新增风格」添加任意多个可自定义名称与提示词的风格按钮（`custom_presets`），自动同步到识别历史的重新整理下拉菜单。
- **容错与历史**：松手后悬浮条提示「AI 整理中…」，超时（默认 10s）或网络/鉴权错误时静默回退上屏原文，绝不丢字；整理后的历史记录在 `HistoryItem` 中同时保留 `raw_text`（原始未整理文本）与 `ai_preset`（所用风格），默认只展示整理后文本，点「展开原文」可查看/上屏原文，并支持在历史里切换任意风格基于原文重新整理（普通未整理的记录也可展开进行事后 AI 整理）。

## 主题与视觉

- 两套调色板挂在 `<html data-theme>`，所有颜色走 CSS 变量；设置窗口与悬浮条同步；设置页全部开关均采用右对齐左右滑块（Toggle Switch）样式。
- **暗色**：SayIt 式纯灰阶（`#1b1b1b` 底 / `#262626` 卡片 / `#333333` 分隔线），**无渐变、无装饰色**，只保留状态语义色（连接点绿/黄、错误红）；卡片配极淡 `1px` 描边（`rgba(255,255,255,0.065)`）提升层次。
- **亮色**：白底 + 深字，同一套变量。
- **设置窗口是无边框窗口**（`decorations: false`），标题栏由页面自绘：44px 高，左侧 26px 的白色 V+声波图形（`ui/icon-glyph.png`，亮色下反色），紧挨着是窗口标题「TapSay 设置」（13px），右侧最小化/最大化/关闭三个按钮（Tauri window API，权限在 `capabilities/default.json`）。空白区 `data-tauri-drag-region` 可拖动、双击最大化；`.rz` 八个不可见手柄调 `startResizeDragging` 实现无边框缩放。窗口的 `title` 仍为「TapSay 设置」、窗口图标为真实图标，所以任务栏显示名字和图标。
- 侧栏（宽 `232px`）与内容区同色，只靠 1px 分隔线区分；9 个分类标签均匀排列，全部采用统一 **19×19 线性 SVG 图标**与 `14.5px` 文字，选中态配柔和圆角高亮与左侧 `3px` 竖条指示器；底部展示权限状态按钮（普通权限时为醒目琥珀按钮，点击直达「常规设置」）与当前触发键。
- **应用图标**：黑白极简 **A2 律动非对称五柱声波**（纯平 `#141414` 深黑圆角方块 + 5 根自然高低起伏的纯白圆角声波条），Windows（`.ico` / 托盘 / 各尺寸 PNG）与安卓（`mipmap-*` 及自适应前景/纯黑背景）同源矢量生成；另有透明底纯白声波 `ui/icon-glyph.png` 供标题栏使用（亮色模式自动反色）。

## 发布与构建

- **Windows**：`cargo build --release` → `target/release/tapsay.exe`（默认 `asInvoker` 普通权限，双击秒开零 UAC 警告，兼容无管理员权限的公司电脑；侧栏独立「常规设置」页集中提供「以管理员身份重启」按钮、「默认以管理员身份启动」开关 `run_as_admin`、「远程桌面与远控兼容」开关 `rdp_hotkey_compat`（默认关闭、附折叠说明与注意事项，开启后通过 `SetWinEventHook` 仅在切入主流 RDP/远控/虚拟机窗口时零空窗无缝重挂置顶 `WH_KEYBOARD_LL`）与双模式「开机自启」，普通权限运行时侧栏左下角醒目琥珀按钮可一键跳转；开启 `run_as_admin` 后每次手动启动自动通过 `ShellExecuteW("runas")` 提权，UAC 取消则优雅降级为普通权限继续启动；开机自启在普通权限下走 `HKCU\...\Run`、管理员权限下走最高权限计划任务）。同时提供 Inno Setup 安装版（`windows/installer/tapsay.iss`，内置全量 0 漏翻简体中文/英文语言包，按 Windows 显示语言自动切换，默认当前用户免 UAC 安装，也可选为所有用户安装）与单文件绿色版。
- **安卓**：`gradle assembleRelease`（已开启 R8 代码混淆与资源裁剪 `isMinifyEnabled` / `isShrinkResources`，并在 `TapSayClient` 单线程复用 `Cipher` / `SecretKeySpec` 减少每帧堆分配），用 `android/keystore/tapsay-release.jks`（密码在 `android/keystore.properties`，两者都不进版本库）。
- **产物**：`dist/` 放 zip、APK 和 `SHA256SUMS.txt`；按约定**只在明确要求时打包**。
- **冒烟测试**：`windows/tools/e2e.ps1` 用临时 `%TEMP%\tapsay-e2e` profile + 本地桩服务 `stub_asr.ps1`（OpenAI 兼容），验证「按住说话 / 轻点锁定 / Esc 取消」三条链路，不需要云端凭证。

## 已知限制

- **RDP / 远控中的热键**：可在「常规设置」开启「远程桌面与远控兼容」以在切入 RDP / VMware / ToDesk / 向日葵等窗口时自动置顶键盘钩子；若目标远控以管理员权限运行而 TapSay 为普通权限，Windows UIPI 仍会拦截按键，需先在「常规设置」点击「以管理员身份重启」。另在同一窗口内直接切全屏或切换多标签页会话时，因顶层 HWND 未变可能不触发 `EVENT_SYSTEM_FOREGROUND`，`Alt+Tab` 切出再切回即可恢复。
- **本地/其他模型没有实时字幕**（整段上传），这是协议决定的。
- **千问工作区 ID**：默认可留空（自动走 `dashscope.aliyuncs.com` / `dashscope-intl.aliyuncs.com` 通用网关）；若使用子业务空间或特定模型要求专有域名，可在高级选项中补填工作区 ID。
- 千问模型在加载旧配置时会自动从 `qwen3-asr-flash-realtime` 迁到 `qwen-audio-3.1-asr-flash-streaming`（两者协议不同）。
- 热词目前只对豆包生效。
- mDNS 是局域网多播，过不了 tailnet；走 Tailscale 时只能靠二维码里的地址直连。

## 后续可做

- **远程打字代理**：被控机跑一个绿色小代理，本地把识别结果通过局域网发过去、在那边本地打字——比对抗 RDP 的输入管线更可靠。
- 设备列表支持局域网自动发现（目前只靠扫码 / 手动添加）。
- 更多识别服务（Whisper API、FunASR 直连等）。
