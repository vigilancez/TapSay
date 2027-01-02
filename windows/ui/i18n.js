// Lightweight bilingual (zh / en) helper for TapSay Windows Settings.
(function () {
  let currentLang = "zh";

  const KEY_EN = {
    "右 Alt": "Right Alt",
    "右 Ctrl": "Right Ctrl",
    "左 Ctrl": "Left Ctrl",
    "左 Alt": "Left Alt",
    "左 Shift": "Left Shift",
    "右 Shift": "Right Shift",
    "菜单键 (Apps)": "Menu (Apps)",
    "空格": "Space",
  };

  // Exact match map for static UI strings, option labels, placeholders & titles.
  const ZH_TO_EN = {
    "TapSay 设置": "TapSay Settings",
    "最小化": "Minimize",
    "最大化": "Maximize",
    "关闭": "Close",
    "切换主题": "Toggle theme",
    "显示明文": "Show secret",
    "隐藏明文": "Hide secret",
    "隐藏": "Hide",
    "有未保存的更改": "Unsaved Changes",
    "你修改了设置但尚未保存，关闭窗口前是否保存本次修改？": "You have unsaved changes. Save them before closing?",
    "放弃更改": "Discard",
    "保存并关闭": "Save & Close",

    // Sidebar nav
    "识别历史": "History",
    "识别服务": "ASR Service",
    "触发与录音": "Trigger & Mic",
    "文本处理": "Post-Process",
    "AI 整理": "AI Polish",
    "手机麦克风": "Phone Mic",
    "硬件控制器": "Hardware Deck",
    "数据备份": "Backup",
    "网络配置": "Network",
    "个性化": "Personalization",
    "常规设置": "General",
    "关于": "About",
    "检查中…": "Checking…",
    "保存": "Save",
    "保存 *": "Save *",
    "保存中…": "Saving…",

    // ASR pane
    "千问模型": "Qwen Model",
    "豆包模型": "Doubao Model",
    "本地模型": "Local Model",
    "OpenAI 兼容": "OpenAI-Compatible",
    "五家各有自己的配置，来回切换不会丢凭证；只保存在本机配置目录里。": "Each backend keeps its own credentials independently, stored only in your local config directory.",
    "豆包模型（火山引擎）": "Doubao Model (Volcengine)",
    "识别模式": "Recognition Mode",
    "Seed-ASR 2.0 双向流式": "Seed-ASR 2.0 Streaming",
    "Seed-ASR 2.0 高精度整句": "Seed-ASR 2.0 High-Accuracy",
    "粘贴火山引擎控制台的 API Key": "Paste your Volcengine console API Key",
    "高级选项（资源 ID / WebSocket / 二遍精修 / 语义顺滑）": "Advanced (Resource ID / WebSocket / Dual-Pass / DDC)",
    "资源 ID": "Resource ID",
    "二遍识别精修（双向流式推荐）": "Dual-Pass Refinement (Recommended for Streaming)",
    "仅对双向流式生效：说话期间照常极速出实时字幕，停顿或说完后自动用非流式大模型再精修一遍（无额外费用）。": "Applies to bidirectional streaming only: keeps instant live captions while speaking, then refines each utterance with the non-streaming model on pause/release (no extra fee).",
    "语义顺滑（去除口语赘词，轻量顺句）": "Semantic Smoothing (DDC, lightweight filler removal)",
    "豆包模型内置轻量顺句（0 额外延迟/费用），自动过滤「呃、啊、那个」与无意义重复；如需深度改写语气或提炼要点，请使用左侧「AI 整理」（DeepSeek 等大模型重度整理）。": "Built-in lightweight cleanup (zero extra latency/cost) filters fillers and repetitions; for heavy rewriting or bullet summaries, use AI Polish (DeepSeek / LLM) in the sidebar.",
    "还没有 API Key？": "Need an API Key?",
    "配置教程": "Setup Guide",
    "打开火山引擎控制台": "Open Volcengine Console",
    "千问模型（阿里云百炼）": "Qwen Model (Alibaba DashScope)",
    "模型版本": "Model Version",
    "官方文档 ↗": "Official Docs ↗",
    "自定义模型 ID": "Custom Model ID",
    "Qwen 4 实时流式": "Qwen 4 Streaming",
    "Qwen 3.1 实时流式": "Qwen 3.1 Streaming",
    "Qwen 3.1 语音消息": "Qwen 3.1 Voice Message",
    "高级选项（工作区 / 区域 / 模型 / VAD）": "Advanced (Workspace / Region / Model / VAD)",
    "工作区 ID（选填）": "Workspace ID (Optional)",
    "可留空（默认走百炼通用网关）": "Optional (uses DashScope universal gateway by default)",
    "区域": "Region",
    "华北2（北京）": "China North 2 (Beijing)",
    "新加坡": "Singapore",
    "美国（弗吉尼亚）": "US (Virginia)",
    "德国（法兰克福）": "Germany (Frankfurt)",
    "中国香港": "Hong Kong (China)",
    "日本（东京）": "Japan (Tokyo)",
    "模型": "Model",
    "语种提示": "Language hints",
    "zh / en，多个用逗号分隔，留空自动识别": "zh / en, comma-separated; leave empty for auto",
    "VAD 模型": "VAD Model",
    "手持 / 近场（near_meeting_16k）": "Near-field (near_meeting_16k)",
    "会议 / 远场（far_field_meeting_16k）": "Far-field / Meeting (far_field_meeting_16k)",
    "近场适合耳麦、桌面近距麦与手机麦（更抗环境杂音）；笔记本内置麦或离麦较远时可切远场。": "Near-field fits headsets, close desktop mics, and phones (better noise rejection); switch to Far-field for built-in laptop or distant mics.",
    "断句静音 (ms)": "Silence timeout (ms)",
    "静音超过这个时长就认为一句话结束（200–6000，默认 800）。": "Ends an utterance after this duration of silence (200–6000 ms, default 800).",
    "保留方言表达（不转成普通话）": "Keep dialect phrasing (do not normalize)",
    "去除口语赘词与自我纠正（轻量顺句）": "Remove spoken fillers & self-corrections (lightweight)",
    "模型内置轻量顺句（0 额外延迟/费用），仅自动去掉「嗯、啊、那个」、重复结巴与口误纠正；如需深度改写语气或提炼要点，请使用左侧「AI 整理」（DeepSeek 等大模型重度整理）。": "Built-in lightweight cleanup (zero extra latency/cost) strips fillers, stutters, and self-corrections; for heavy rewriting or bullet summaries, use AI Polish (DeepSeek / LLM) in the sidebar.",
    "语音消息模式开启实时字幕预览": "Enable live preview captions in Voice Message mode",
    "仅对 Qwen 3.1 语音消息生效：默认关闭、松手后直接出完整句子；开启后说话期间悬浮条也会边说边显示实时预览。": "Applies to Qwen 3.1 Voice Message only: off by default (outputs final sentence on release); enable to show live preview captions while speaking.",
    "打开阿里云百炼控制台": "Open DashScope Console",
    "转写模式": "Transcription Mode",
    "逐字原话 (VERBATIM)": "Verbatim (VERBATIM)",
    "智能顺句 (SMART)": "Smart Polish (SMART)",
    "粘贴 Google AI Studio API Key (AIza...)": "Paste your Google AI Studio API Key (AIza...)",
    "高级选项（模型 / 语种 / 反代地址）": "Advanced (Model / Language / Custom Endpoint)",
    "留空自动识别 88 语种，如 zh-CN,en-US": "Leave empty for auto-detect (88 languages), e.g. zh-CN,en-US",
    "如需通过本地代理访问，请在左侧「网络配置」统一开启全局代理。": "To route through a local proxy, enable Global Proxy under Network in the sidebar.",
    "自定义接口地址": "Custom Endpoint",
    "留空直连 generativelanguage.googleapis.com": "Leave empty to connect directly to generativelanguage.googleapis.com",
    "打开 Google AI Studio": "Open Google AI Studio",
    "Nova-3 多语种": "Nova-3 Multilingual",
    "Nova-2 通用": "Nova-2 General",
    "粘贴 Deepgram Console API Key": "Paste your Deepgram Console API Key",
    "高级选项（模型 / 语言 / 标点 / 自定义地址）": "Advanced (Model / Language / Punctuation / Endpoint)",
    "全局代理": "Global Proxy",
    "测试代理": "Test Proxy",
    "启用全局代理": "Enable Global Proxy",
    "代理协议": "Proxy Protocol",
    "代理地址": "Proxy Address",
    "multi（多语种混说）/ zh-CN / en-US": "multi (code-switching) / zh-CN / en-US",
    "智能标点与数字格式化 (smart_format)": "Smart punctuation & formatting (smart_format)",
    "自定义 WebSocket": "Custom WebSocket",
    "留空直连 wss://api.deepgram.com/v1/listen": "Leave empty to connect directly to wss://api.deepgram.com/v1/listen",
    "打开 Deepgram 控制台": "Open Deepgram Console",
    "服务预设": "Service Presets",
    "Groq 极速": "Groq Fast",
    "本地服务": "Local Server",
    "一键填入 Groq / OpenAI / 本地服务（whisper.cpp、faster-whisper、FunASR 等）的地址与推荐模型；点击预设不会清空已填的 API Key。": "One-click presets for Groq, OpenAI, or local servers (whisper.cpp, faster-whisper, FunASR); clicking a preset keeps your existing API Key.",
    "快速入口：": "Quick links:",
    "Groq 控制台": "Groq Console",
    "OpenAI 控制台": "OpenAI Console",
    "本地模型（OpenAI 兼容）": "Local Model (OpenAI-Compatible)",
    "本地服务可留空": "Optional for local servers",
    "语言": "Language",
    "这个协议是整段上传：录音时悬浮条显示「录音中」，松手后才变成「识别中…」，没有实时字幕。": "Batch upload protocol: the overlay shows Listening while recording and Transcribing after release (no live captions).",
    "测试连接": "Test Connection",
    "发送 0.3 秒静音握手，验证网络与 API Key 是否可用": "Send a 0.3s silent handshake to verify network & API Key",

    // Trigger & Recording pane
    "触发键与模式": "Trigger Key & Mode",
    "启用键盘触发键": "Enable Keyboard Trigger Key",
    "仅外设触发模式：已彻底释放键盘主触发键，不占用任何键盘快捷键；可通过 TapSay Deck 硬件控制器与手机麦克风触发语音输入（硬件按键触发模式可在「硬件控制器」页独立设置）。": "Peripherals-only mode: releases the keyboard trigger key completely so no shortcut is claimed. Trigger voice input via TapSay Deck or Phone Mic (configure Deck button mode under Hardware Deck).",
    "当前触发键": "Trigger Key",
    "触发模式": "Trigger Mode",
    "仅按住说话": "Hold to Talk Only",
    "仅点击开关": "Click to Toggle Only",
    "混合模式": "Hybrid (Hold + Tap)",
    "轻点判定阈值": "Tap vs Hold Threshold",
    "触发键": "Trigger Key",
    "当前": "Current",
    "修改": "Change",
    "按下新键…": "Press a key…",
    "按住说话，松开上屏；轻点一下会锁定录音，再按一次结束。录音中按 Esc 取消。": "Hold to speak and release to insert; tap to lock recording and press again to stop. Press Esc to cancel.",
    "轻点 / 长按判定": "Tap vs Hold Threshold",
    "阈值": "Threshold",
    "短于这个时间算「轻点」（锁定录音），长于则算「按住说话」。": "Shorter presses lock recording (tap); longer presses use push-to-talk (hold).",
    "麦克风": "Microphone",
    "输入设备": "Input Device",
    "测试麦克风": "Test Mic",
    "停止测试": "Stop Test",
    "点击后说话，观察右侧音量柱是否跳动": "Click and speak to watch the vertical level meter",
    "点击后说话，观察绿色音量条是否跳动": "Click and speak to verify the live green meter",
    "留空使用系统默认麦克风。手机当麦克风在「手机麦克风」页单独开关。": "Leave empty to use the system default mic. Configure phone mic under Phone Mic.",

    // Text pane
    "标点与空白": "Punctuation & Whitespace",
    "标点替换为空格": "Replace sentence punctuation with spaces",
    "去掉识别结果末尾的句号": "Strip trailing period",
    "将常见句读标点换为空格并合并多余空白，保留 3.14、10:30 等数字格式。": "Converts common punctuation to single spaces while preserving numbers like 3.14 or 10:30.",
    "上屏方式": "Output Mode",
    "剪贴板粘贴（默认）": "Clipboard Paste (Default)",
    "模拟键盘（SendInput）": "SendInput Typing",
    "剪贴板恢复延迟": "Clipboard restore delay",
    "Win11 记事本 / RichEditD2DPT 直插兼容（推荐）": "Win11 Notepad / RichEditD2DPT direct insert (Recommended)",
    "实时预览": "Live Preview",
    "输入一句话，看看最终会打出什么": "Type a sentence to preview the processed output",
    "输入一句话，这里显示最终会打出的文字": "Processed output will appear here",
    "填示例": "Fill Sample",
    "示例：中午吃西红柿炒蛋还是红烧肉？顺便帮我带杯咖啡。": "Sample: Let's grab lunch at 12:30, and maybe coffee after?",
    "自定义热词": "Custom Hotwords",
    "输入热词后回车，例如：豆包、飞书、Kubernetes": "Type a hotword and press Enter (e.g. TapSay, Kubernetes)",
    "热词影响的是识别（听成什么字），不会改写已经识别出来的文字。": "Hotwords bias ASR recognition and do not rewrite already-transcribed text.",

    // AI Polish pane
    "触发方式": "Trigger Mode",
    "启用 AI 整理": "Enable AI Polish",
    "键盘触发方式": "Keyboard Trigger Mode",
    "触发键模式": "Trigger Key Mode",
    "独立触发键": "Dedicated Key",
    "合并到主触发键": "Merge into Primary Key",
    "仅外设模式：不占用任何键盘 AI 快捷键（右 Ctrl 彻底释放，主触发键保持纯语音输入）；开启 AI 整理后通过手机麦克风「AI 整理说话」、TapSay Deck 硬件控制器「AI 键」及「识别历史」重新整理来触发。": "Peripherals-only mode: claims no keyboard AI shortcut (Right Ctrl released, primary key stays pure voice input); triggered via Phone Mic AI Polish, TapSay Deck AI key, and History re-polish.",
    "语音按键触发模式": "Voice Button Trigger Mode",
    "启用 AI 整理（按专用触发键说话时自动润色）": "Enable AI Polish (auto-polish when using the AI trigger key)",
    "AI 触发键": "AI Trigger Key",
    "主触发键保持原样零延迟秒上屏；按住 AI 触发键说话，松开后自动经大模型去口头禅、纠错并整理后上屏（失败或超时自动回退原文，绝不丢字）。": "Your primary key stays instant; hold the AI key to clean filler words and polish text via LLM (falls back to raw text on timeout/error).",
    "模型服务": "LLM Provider",
    "DeepSeek（默认）": "DeepSeek (Default)",
    "OpenAI 兼容": "OpenAI-Compatible",
    "两套配置独立保存，来回切换不丢凭证；只保存在本机配置目录里。": "Both provider configs are saved independently in your local config directory.",
    "粘贴 DeepSeek 开放平台的 API Key": "Paste your DeepSeek API Key",
    "高级选项（Base URL / 模型）": "Advanced (Base URL / Model)",
    "打开 DeepSeek 开放平台": "Open DeepSeek Console",
    "本地模型（如 Ollama）可留空": "Optional for local models (e.g. Ollama)",
    "使用当前表单里的配置发送一句示例测试": "Send a sample prompt using the current form settings",
    "整理风格与提示词": "Style & System Prompt",
    "风格名称": "Style Name",
    "例如：邮件润色、英文翻译": "e.g. Email Polish, English Translation",
    "删除": "Delete",
    "输入自定义系统提示词…": "Enter custom system prompt…",

    // Phone pane
    "蓝牙连接（免扫码）": "Classic Bluetooth (No QR Needed)",
    "允许已通过系统蓝牙配对的手机推送音频": "Allow system-paired Android phones to stream audio over Bluetooth",
    "网络连接（局域网 / Tailscale）": "Network Bridge (LAN / Tailscale)",
    "允许已配对的手机通过网络推送音频": "Allow paired phones to stream audio over LAN or Tailscale",
    "端口": "Port",
    "广播地址": "Advertise Address",
    "扫码配对": "Scan to Pair",
    "手机和电脑连同一个 Wi-Fi，用 TapSay App 扫描这个码。音频用二维码里的密钥加密后传输，只有配对过的手机能连。": "Connect your phone to the same Wi-Fi and scan this QR code in the TapSay Android app. Audio is encrypted end-to-end with the key inside.",
    "重新生成配对密钥": "Reset Pairing Secret",
    "未启用": "Disabled",

    // History pane
    "保存识别历史": "Save recognition history",
    "已关闭识别历史保存：电脑语音、手机麦克风与手机直发文字均不会写入本地历史记录；若因切换窗口触发拦截，将自动临时复制到剪贴板。": "History saving is off: PC voice, phone mic, and phone direct text are not written to disk; text intercepted by a window switch will be copied to the clipboard temporarily.",
    "保留条数": "Keep items",
    "自动清理": "Auto-prune",
    "超过 7 天": "Older than 7 days",
    "超过 30 天": "Older than 30 days",
    "不限": "Never",
    "清空历史": "Clear History",

    // Backup pane
    "导出数据": "Export Data",
    "应用设置（触发键、上屏方式、标点处理、主题等）": "App settings (hotkey, output mode, post-processing, theme, language)",
    "AI 服务与 API Key（识别服务 / AI 整理配置与自定义风格）": "ASR & AI Polish settings, API keys, and custom styles",
    "文件含 AI 服务明文密钥，请妥善保管": "This file contains plaintext API keys — store it securely",
    "不导出开机自启，以及手机麦克风的网络连接、蓝牙连接和配对密钥设置。": "Excludes machine-bound autostart and phone mic LAN/Bluetooth/pairing settings.",
    "导出备份文件…": "Export Backup…",
    "导入数据": "Import Data",
    "仅覆盖备份文件中包含的模块，自动保留本机开机自启及手机麦克风（网络/蓝牙/配对）设置；识别历史采用合并去重，不丢失本机已有记录，导入后立即生效。": "Only overwrites modules present in the backup while preserving local autostart and phone mic settings. History is merged and deduplicated immediately.",
    "选择备份文件导入…": "Select Backup File…",
    "文件": "File",
    "导出时间": "Exported",
    "包含内容": "Includes",
    "确认导入": "Confirm Import",
    "取消": "Cancel",

    // General pane
    "悬浮气泡排版": "Floating Capsule Layout",
    "左侧居中（默认）": "Left Centered (Default)",
    "右侧居中": "Right Centered",
    "底部居中": "Bottom Centered",
    "顶部居中": "Top Centered",
    "顶栏状态头": "Top Status Header",
    "音量动效样式": "Audio Visualizer Style",
    "动态声波（默认）": "Sound Wave (Default)",
    "三色电平条": "RGB Studio Meter",
    "单色电平条": "Monochrome Meter",
    "中心对称电平条": "Center Symmetric Meter",
    "竖向三色电平条": "Vertical RGB Meter",
    "竖向单色电平条": "Vertical Monochrome Meter",
    "实时预览场景": "Live Preview Scene",
    "单行": "Single-Line",
    "多行（默认）": "Multi-Line (Default)",
    "AI 多行": "AI Multi-Line",
    "打开「个性化」页时会在屏幕底部自动常驻显示真实悬浮气泡，点击上方任意排版、动效或预览场景均可即时切换对比；切去其他设置页、窗口失焦/最小化或关闭设置窗口时自动隐藏（记得点右下角「保存」生效）。": "Automatically displays a persistent live preview capsule at the bottom of your screen whenever this tab is open. Switch any layout, visualizer, or preview scene above to compare live; automatically hides when leaving this tab, losing focus, minimizing, or closing Settings (click Save to persist).",
    "界面语言": "Interface Language",
    "跟随系统": "System Default",
    "默认跟随 Windows 显示语言（中文系统显示简体中文，其他系统显示英文），切换后立即生效。": "Follows Windows UI language by default (Simplified Chinese on Chinese systems, English otherwise). Takes effect immediately.",
    "运行权限": "Privileges",
    "当前权限": "Current level",
    "以管理员身份重启": "Restart as Administrator",
    "默认以管理员身份启动（下次打开自动提权）": "Always launch as administrator (auto-elevate on startup)",
    "开启后无论安装版还是单文件版，下次手动启动时都会自动请求管理员权限，方便往管理员窗口打字；若 UAC 点取消仍会以普通权限启动。": "Automatically requests elevation on next launch so you can type into elevated windows; cancelling UAC gracefully falls back to standard mode.",
    "远程桌面与远控兼容": "Remote Desktop & VM Compatibility",
    "切入远程软件时自动置顶热键监听（按需开启）": "Auto re-top hotkey listener in remote / VM windows (opt-in)",
    "解决在 Windows 远程桌面（RDP / mstsc）、Windows App、mRemoteNG、VMware、ToDesk、向日葵等远控或虚拟机窗口内按触发键无反应的问题。": "Fixes swallowed trigger keys inside RDP (mstsc), Windows App, mRemoteNG, VMware, ToDesk, Sunlogin, RustDesk, AnyDesk, Parsec, and other remote/VM clients.",
    "使用说明与已知注意事项（权限 / 全屏 / 安全软件与游戏兼容）": "Guide & precautions (privileges / fullscreen / AV & games)",
    "1. 工作原理与适用范围": "1. How It Works & Supported Clients",
    "2. 推荐搭配设置": "2. Recommended Setup",
    "3. 开启后可能遇到的问题与注意事项": "3. Known Trade-offs & Notes",
    "开机自启": "Launch at Startup",
    "登录 Windows 后自动启动 TapSay": "Start TapSay automatically when signing in to Windows",
    "普通权限下通过系统登录启动项生效（免 UAC）；以管理员身份开启时自动使用最高权限计划任务（开机免 UAC 管理员启动）。": "Uses HKCU Run (no UAC) in standard mode, or a highest-privilege Scheduled Task when enabled as administrator.",

    // Hardware Deck pane
    "USB Vendor HID 直连，无需键盘钩子即可 100% 穿透远程桌面（RDP）与虚拟机。按下实物按键或拧动旋钮会实时点亮图示与标注。": "Direct USB Vendor HID bypasses keyboard hooks for 100% reliable RDP / VM triggering. Physical key presses and knob turns light up the deck and callouts live.",
    "旋钮旋转": "Knob Spin",
    "旋钮按压": "Knob Press",
    "圆形键 · 按键 1": "Circle Key · Key 1",
    "AI 键 · 按键 2": "AI Key · Key 2",
    "声波键 · 按键 3": "Wave Key · Key 3",
    "基础与状态灯": "Controller & Status LED",
    "启用 USB 硬件控制器（TapSay Deck）": "Enable USB Hardware Controller (TapSay Deck)",
    "反转旋钮顺/逆时针方向": "Invert rotary knob CW / CCW direction",
    "启用旋钮底圈 RGB 状态灯联动": "Sync under-knob RGB status ring",
    "待机冰蓝 · 录音深蓝 · AI 紫 · 上屏绿": "Idle Ice Blue · Rec Deep Blue · AI Purple · Done Green",
    "高级灯珠选项": "Advanced LED Options",
    "修正灯珠色序（微雪 RP2040-Zero 红绿通道互换）": "Swap R/G LED channels (for Waveshare RP2040-Zero RGB order)",
    "仅在测试灯效红绿颜色颠倒时勾选": "Enable only if Red and Green appear swapped during LED test",
    "氛围灯亮度": "LED Brightness",
    "测试灯效": "Test LED",
    "旋钮与按键自定义映射": "Knob & Key Custom Mapping",

    // About pane
    "版本": "Version",
    "检查更新": "Check for Updates",
    "数据目录": "Data Folder",
    "项目链接": "Links",
    "官方网站 ↗": "Official Website ↗",
    "用法": "How to Use",
    "按住触发键说话，松开后文字直接出现在当前光标处。": "Hold the trigger key to speak; release to insert text at your cursor.",
    "轻点触发键锁定录音，再按一次结束并上屏。": "Tap the trigger key to lock recording; press again to finish and insert.",
    "录音中按 Esc 取消，不输出任何文字。": "Press Esc while recording to cancel without inserting anything.",
    "手机和电脑同时触发时，先开始的优先，另一方会被忽略。": "If PC and phone trigger at the same time, the first one wins.",
    "默认采用隐身剪贴板粘贴（不进 Win+V 历史、粘贴后自动恢复原文字/截图/文件，全面兼容 RDP、ToDesk、向日葵、VMware 等远控与虚拟机），也可在「文本处理」切换为纯模拟键盘（SendInput）模式。": "Defaults to Stealth Clipboard Paste (skips Win+V history, auto-restores previous text, screenshots & files, works across RDP, ToDesk, Sunlogin, VMware & other remote/VM clients); switch to pure SendInput typing in Post-Process.",
    "打开日志目录": "Open Log Folder",
    "退出 TapSay": "Quit TapSay",
  };

  // Paragraphs containing inline <code> or <b> tags, keyed by element ID or container match.
  const RICH_HTML_EN = [
    {
      match: "开启后，全部云端识别服务",
      en: 'When enabled, all cloud ASR providers (Doubao / Qwen / Gemini / Deepgram / OpenAI &amp; Groq), AI Polish, and update checks route through this proxy; loopback hosts (<code>127.0.0.1</code> / <code>localhost</code>) always bypass automatically.',
    },
    {
      match: "HTTP 与 SOCKS5 均支持全链路",
      en: 'Both HTTP and SOCKS5 work across all WebSocket and HTTP endpoints (including <code>user:pass@host:port</code> auth); pasting a URL with <code>http://</code> or <code>socks5://</code> auto-selects the protocol. Windows system proxy is not read automatically.',
    },
    {
      match: "volc.seedasr.sauc.duration",
      en: 'Default <code>volc.seedasr.sauc.duration</code> (Seed-ASR 2.0 duration billing). Personal users normally do not need to change this.',
    },
    {
      match: "留空时自动连接阿里云百炼通用网关",
      en: 'Leave empty to use the universal DashScope gateway (<code>dashscope.aliyuncs.com</code>); only fill Workspace ID for sub-workspaces or 404 errors.',
    },
    {
      match: "会向",
      en: 'Uploads 16 kHz WAV to <code>{Base URL}/audio/transcriptions</code> and automatically sends Custom Hotwords as the prompt.',
    },
    {
      match: "粘贴前备份原剪贴板文字、截图",
      en: 'Backs up your clipboard text, screenshots (PNG / DIB, up to 64 MB), and copied/cut file paths, tags the write to skip Win+V history &amp; cloud sync, sends <code>Ctrl+V</code>, and restores your previous clipboard after this delay (works across Microsoft RDP, ToDesk, Sunlogin, RustDesk, VMware, and other remote/VM clients; increase slightly on slow links); set to <code>0 ms</code> to skip restoring.',
    },
    {
      match: "检测到本机 Win11 记事本",
      en: 'Types directly via <code>SendInput + Unicode</code> without touching the clipboard; switches to native <code>EM_REPLACESEL</code> inside local Win11 Notepad (<code>RichEditD2DPT</code>) to avoid CJK tofu boxes.',
    },
    {
      match: "微软 RDP 远程桌面原生支持此模式",
      en: 'Note: Microsoft RDP natively supports this mode, whereas ToDesk, Sunlogin, RustDesk, VMware, and similar remote/VM clients typically forward physical keycodes only and drop Unicode virtual keys (<code>VK_PACKET</code>) — use <b>Clipboard Paste</b> for those.',
    },
    {
      match: "远程桌面（RDP /",
      en: 'Remote desktop and VM clients (<code>mstsc</code>, <code>msrdc</code>, Hyper-V, mRemoteNG, MobaXterm, Royal TS, RDM, VMware, VirtualBox, ToDesk, Sunlogin, RustDesk, AnyDesk, TeamViewer, Parsec, Moonlight, VNC, Citrix) install their own keyboard hooks on focus.',
    },
    {
      match: "仅在切入上述远程 / 虚拟机窗口时",
      en: 'Uses zero-polling Windows <code>SetWinEventHook</code> events and <b>only re-tops the hook when entering those remote / VM windows</b>; everyday apps and games are never touched.',
    },
    {
      match: "优先以管理员权限运行：",
      en: '<b>Run as Administrator:</b> If your remote client runs elevated, click <b>Restart as Administrator</b> above (and enable auto-elevation) so Windows UIPI does not block hotkeys.',
    },
    {
      match: "保持隐身剪贴板粘贴模式：",
      en: '<b>Keep Clipboard Paste:</b> In Post-Process, keep <b>Clipboard Paste</b> enabled to prevent CJK tofu boxes inside RDP.',
    },
    {
      match: "切窗稍等半秒：",
      en: '<b>Pause ~0.5s on focus:</b> Wait ~0.5–1s after focusing a remote window for TapSay to finish re-topping.',
    },
    {
      match: "安全软件 / 企业 EDR 提示：",
      en: '<b>AV / EDR alerts:</b> Although limited to remote windows, strict enterprise EDR tools may still flag hook re-installation; add an exclusion if prompted.',
    },
    {
      match: "小众远控未命中：",
      en: '<b>Unlisted clients:</b> Covers 20+ mainstream remote/VM apps; niche clients outside the built-in list will be skipped.',
    },
    {
      match: "触发键在远程电脑内不可用：",
      en: '<b>Trigger key swallowed locally:</b> Your trigger key (default Right Alt) is intercepted locally and will not reach the remote PC.',
    },
    {
      match: "与其他本机改键工具的冲突：",
      en: '<b>Key remapper priority:</b> If AutoHotkey / PowerToys / Quicker binds the same trigger key, TapSay takes priority when entering remote windows.',
    },
    {
      match: "按控制器从上到下的实体顺序排列",
      en: 'Ordered top-to-bottom to match the physical TapSay Deck. Saves immediately without reflashing firmware. Shortcuts support combos like <code>Enter</code>, <code>Win+D</code>, or <code>Ctrl+Shift+V</code>.',
    },
    {
      match: "窗口直接切全屏 / 多标签页切换",
      en: '<b>Fullscreen / tab switch / lock screen:</b> Switching to fullscreen within the same window, changing tabs in multi-tab clients, or returning from <code>Win+L</code> may not fire a foreground change; <code>Alt+Tab</code> out and back once to recover.',
    },
  ];

  function translateKeyName(name) {
    if (currentLang !== "en" || !name) return name || "";
    if (KEY_EN[name]) return KEY_EN[name];
    const m = /^小键盘\s*(\d+)$/.exec(name);
    if (m) return "Numpad " + m[1];
    return name;
  }

  function applyDomLanguage(lang) {
    currentLang = lang === "en" ? "en" : "zh";
    document.documentElement.lang = currentLang === "en" ? "en" : "zh-CN";
    document.title = currentLang === "en" ? "TapSay Settings" : "TapSay 设置";

    // Rich elements with inline <code> / <b>
    document.querySelectorAll("p.help, .compat-group li").forEach((el) => {
      if (el.dataset.zhHtml === undefined) {
        const text = el.textContent || "";
        const hit = RICH_HTML_EN.find((r) => text.includes(r.match));
        if (hit) {
          el.dataset.zhHtml = el.innerHTML;
          el.dataset.enHtml = hit.en;
        }
      }
      if (el.dataset.zhHtml !== undefined) {
        el.innerHTML = currentLang === "en" ? el.dataset.enHtml : el.dataset.zhHtml;
      }
    });

    // Pure text nodes
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const parent = node.parentElement;
      if (!parent || parent.tagName === "SCRIPT" || parent.tagName === "STYLE" || parent.tagName === "CODE") {
        continue;
      }
      if (parent.dataset && parent.dataset.zhHtml !== undefined) continue;
      if (node._zhOrig === undefined) {
        const raw = node.nodeValue || "";
        const trimmed = raw.trim();
        if (trimmed && ZH_TO_EN[trimmed]) {
          node._zhOrig = raw;
          node._enMapped = raw.replace(trimmed, ZH_TO_EN[trimmed]);
        }
      }
      if (node._zhOrig !== undefined) {
        node.nodeValue = currentLang === "en" ? node._enMapped : node._zhOrig;
      }
    }

    // Placeholders & titles
    document.querySelectorAll("[placeholder]").forEach((el) => {
      if (el.dataset.zhPh === undefined) {
        const ph = el.getAttribute("placeholder") || "";
        if (ZH_TO_EN[ph]) {
          el.dataset.zhPh = ph;
          el.dataset.enPh = ZH_TO_EN[ph];
        }
      }
      if (el.dataset.zhPh !== undefined) {
        el.setAttribute("placeholder", currentLang === "en" ? el.dataset.enPh : el.dataset.zhPh);
      }
    });

    document.querySelectorAll("[title]").forEach((el) => {
      if (el.dataset.zhTitle === undefined) {
        const t = el.getAttribute("title") || "";
        if (ZH_TO_EN[t]) {
          el.dataset.zhTitle = t;
          el.dataset.enTitle = ZH_TO_EN[t];
        }
      }
      if (el.dataset.zhTitle !== undefined) {
        el.setAttribute("title", currentLang === "en" ? el.dataset.enTitle : el.dataset.zhTitle);
      }
    });
  }

  window.TAPSAY_I18N = {
    getLang: () => currentLang,
    isEn: () => currentLang === "en",
    t: (zh, en) => (currentLang === "en" ? en : zh),
    keyName: translateKeyName,
    applyDomLanguage,
  };
})();
