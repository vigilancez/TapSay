# TapSay 安卓端开发与协议说明

本文面向需要构建、调试或修改 TapSay 安卓 App 的开发者。手机端只负责采集和推流，不做语音
识别，也不显示识别文字。

## 1. 技术栈与工程结构

| 项目 | 值 |
| --- | --- |
| 语言 | Kotlin 2.0.20 |
| UI | Jetpack Compose（BOM 2024.09.02，Material 3） |
| 构建 | Gradle 8.7 + AGP 8.5.2 |
| SDK | compileSdk 35 / targetSdk 35 / minSdk 26 |
| Java | 17 |
| 网络 | OkHttp 4.12.0 WebSocket |
| 二维码 | zxing-android-embedded 4.3.0（`ScanContract`） |

```
android/
  settings.gradle.kts
  build.gradle.kts
  gradle.properties
  gradle/wrapper/gradle-wrapper.properties
  app/build.gradle.kts
  app/src/main/AndroidManifest.xml
  app/src/main/java/com/tapsay/mic/
    MainActivity.kt        Compose 入口 + FLAG_KEEP_SCREEN_ON
    MainViewModel.kt       连接/录音/配对状态机，暴露 MainUiState
    TapSayClient.kt       WebSocket、握手、AES-GCM、分帧
    AudioCapture.kt        AudioRecord 采集线程 + RMS
    PairingStore.kt        QR 解析 + SharedPreferences("pairing")
    NsdDiscovery.kt        _tapsay._tcp. 浏览与解析
    Crypto.kt              HMAC-SHA256 / base64url
    ui/MainScreen.kt       主界面与手势
    ui/Theme.kt            Material 3 主题
```

## 2. 用 Android Studio 打开并构建

1. 安装 Android Studio（Ladybug 2024.2.1 或更新），确认 SDK Manager 里装了
   **Android SDK Platform 35** 与 **Build-Tools 35**。
2. **File → Open** 选择 `C:\Projects\TapSay\android`，等待 Gradle Sync。
3. 首次同步会生成 `local.properties`，并按照 wrapper 配置下载 Gradle 8.7。
4. **Build → Build Bundle(s) / APK(s) → Build APK(s)**。
5. 产物在 `app/build/outputs/apk/debug/app-debug.apk`，可 `adb install -r` 安装。

仓库只提交了 `gradle/wrapper/gradle-wrapper.properties`，没有 wrapper 的 jar 和脚本（生成它们
要求本机已有 Gradle）。Android Studio 会按配置自行下载 Gradle 发行版，因此 IDE 构建不受影响。
若想用命令行：

```powershell
# 先让 Android Studio 同步一次，或在装有 Gradle 的机器上执行：
gradle wrapper --gradle-version 8.7
.\gradlew.bat assembleDebug
```

> 当前开发机没有 Android SDK / JDK / Gradle，本项目未在本机执行过编译。代码按上述固定版本组合
> 编写；如果构建报错，先确认 Android Studio 使用的是 JDK 17 和 SDK 35。

## 3. 配对

### 3.1 二维码

电脑端「设置 → 手机麦克风」启用后显示二维码，内容固定为：

```
tapsay://pair?v=1&id=<pairId>&h=<IPv4>&p=<port>&k=<base64url 32 字节密钥>
```

| 参数 | 含义 |
| --- | --- |
| `v` | 协议版本，目前必须为 `1` |
| `id` | 电脑的 pair id（UUID），同时用于 mDNS TXT 匹配和握手校验 |
| `h` | 电脑在局域网中的 IPv4 地址 |
| `p` | WebSocket 端口 |
| `k` | 32 字节配对密钥，base64url、无填充 |

App 解析成功后立刻写入 SharedPreferences（文件名 `pairing`，键 `host`、`port`、`pairId`、
`secret`），随后连接。`secret` 以 base64url 形式保存。

### 3.2 手动输入

`手动输入地址` 对话框只需要 IP、端口、密钥；pair id 在收到 `hello` 时取得，认证成功后与地址
一起保存。密钥输入错误时电脑返回 `deny`，连续 3 次会清除本地配对并要求重新扫码。

### 3.3 mDNS 自动发现（仅作兜底）

电脑广播 `_tapsay._tcp.local.`，TXT 记录包含：

| 键 | 值 |
| --- | --- |
| `id` | pair id |
| `v` | `1` |
| `name` | 主机名 |

连接顺序是固定的：**先用扫码/保存的地址直连**，只有它失败了才启动 mDNS，最多等 4 秒找一个候选，
再试一次；两次都失败就停下并把原因显示出来，等你点「重新连接」。首连不再等待发现，也不会被
发现结果抢跑。

发现结果会被过滤：只接受 RFC1918 的 IPv4（`192.168/16`、`10/8`、`172.16/12`），跳过 `100.64/10`
（Tailscale 等 VPN）、`169.254/16` 链路本地和 IPv6。电脑那边同样只广播一个 LAN 地址，所以正常情况
下扫码地址和发现地址是一致的。

`NsdManager` 同时只允许一个解析，因此 `onServiceFound` 里的服务先入队再串行 `resolveService`。
`CHANGE_WIFI_MULTICAST_STATE` 用于持有 MulticastLock，提高 mDNS 成功率。

## 4. 日常使用

| 操作 | 行为 |
| --- | --- |
| 按住大按钮 | 按下即开始采集/推流，松开结束并让电脑上屏 |
| 轻点（按下到松开 < 300 ms） | 松开后保持录音（「已锁定」），下一次轻点停止 |
| 录音中离开 App | `ON_STOP` 时自动结束录音 |
| 前台 | 屏幕保持常亮（`FLAG_KEEP_SCREEN_ON`） |
| 电脑忙 | 显示「电脑正在别处录音」，本次不推流 |

大按钮直径 220 dp；上方是 RMS 电平条（约 25 次/秒刷新）和已录秒数。

## 5. 协议摘要（v1）

### 5.1 传输

- 手机连接 `ws://<host>:<port>/`，局域网内明文 TCP。
- 认证完成前使用 WebSocket 文本帧；认证完成后手机只发二进制帧。
- 电脑永远不会向手机发送二进制帧（收到会忽略并记日志）。

### 5.2 握手

| 方向 | 消息 | 说明 |
| --- | --- | --- |
| PC → 手机 | `{"t":"hello","v":1,"id":"<pairId>","n":"<base64url 8 字节>","name":"<主机名>"}` | 连接建立后 PC 先发 |
| 手机 → PC | `{"t":"auth","proof":"<base64url 32 字节>"}` | 校验 pairId 后计算 proof |
| PC → 手机 | `{"t":"ready","v":1}` | 认证成功；手机进入「已连接」 |
| PC → 手机 | `{"t":"deny"}` | 认证失败，随后关闭连接 |

密钥派生（全部为 HMAC-SHA256）：

| 名称 | key | message |
| --- | --- | --- |
| `authKey` | `secretBytes`（32 字节原始密钥） | `"tapsay/v1/auth"` 的 UTF-8 |
| `proof` | `authKey` | `nonceBytes(8) ‖ pairIdUtf8` |
| `audioKey` | `secretBytes` | `"tapsay/v1/audio"` 的 UTF-8 |

`n`、`proof` 和二维码里的 `k` 都使用 base64url 无填充编码。`nonceBytes` 是 `n` 解码后的 8 字节。

### 5.3 开始/结束一次录音

在认证成功（第一个 `ready`）之后：

1. 手机发送加密二进制帧，明文 `[1]`（KIND_START）。
2. 电脑回复文本帧（**第二个 ready/busy**）：
   - `{"t":"ready"}`：接受，可以开始送 PCM；
   - `{"t":"busy"}`：电脑正在录音（本地或其他手机），本次忽略。连接保持，App 停止采集并提示。
3. 手机发送 KIND_PCM 帧（约 40 ms 一帧）和 KIND_STOP/KIND_CANCEL。
4. PC 收到 KIND_STOP 后结束并上屏；收到 KIND_CANCEL 则丢弃本次识别。

App 在按下按钮后立刻开始采集，但会把音频帧暂存在内存里（最多 25 帧，约 1 秒），等第二个
`ready` 到达后再按顺序加密发送；收到 `busy` 则丢弃这些帧，保证「电脑忙时不推音频」。连接断开时
客户端立即停止推流并让 UI 报错。

### 5.4 二进制帧格式

每一帧都是手机 → 电脑：

```
+---------------------------+--------------------------------------+
| u32 序号（大端，从 1 开始） | AES-256-GCM 密文（含 16 字节 tag）     |
+---------------------------+--------------------------------------+
```

| 偏移 | 长度 | 字段 |
| --- | --- | --- |
| 0 | 4 | 无符号 32 位大端序号 |
| 4 | N | AES-256-GCM 输出（密文 + 16 字节认证 tag） |

- 算法：`AES/GCM/NoPadding`，256 位密钥，无 AAD。
- GCM nonce（12 字节）= 握手得到的 `nonceBytes(8 字节)` ‖ `序号(4 字节，大端)`。
- 序号在一条 WebSocket 连接内从 1 开始递增，每发一帧加 1，**跨录音会话不重置**（否则会重用
  GCM nonce，电脑也会按「序号不大于上一帧」拒绝）。
- 明文 = `[1 字节 kind][body]`。

| kind | 含义 | body |
| --- | --- | --- |
| 1 | 开始录音 | 空 |
| 2 | 结束录音（上屏） | 空 |
| 3 | 取消（不上屏） | 空 |
| 4 | PCM | 16 kHz、单声道、小端 int16 |

PCM 帧通常包含 640 个采样（1280 字节），约每 40 ms 一帧。

### 5.5 断线与错误

| 情况 | 手机行为 |
| --- | --- |
| TCP/WebSocket 断开 | 立即停止采集；已排队帧因 `authReady=false` 全部丢弃；状态显示「连接断开」 |
| 握手 8 秒无 `ready` | 关闭连接，提示连接超时 |
| 配对被拒绝 | 关闭连接；累计 3 次后清除配对 |
| START 被 busy | 丢弃预录帧，停止采集，提示「电脑正在别处录音」；连接保留 |
| mDNS 解析失败 | 回退到保存地址；仍失败则提示连接错误，可手动输入 |

## 6. 实现要点

- **线程**：OkHttp 回调线程只处理文本消息；帧加密和发送都在单线程 `tapsay-tx` 上完成，因此
  序号、GCM nonce 和 START→PCM→STOP 的顺序天然串行。音频编码（short → little-endian bytes）在
  `tapsay-audio` 采集线程完成。
- **AudioRecord**：`MediaRecorder.AudioSource.MIC`、16 kHz、`CHANNEL_IN_MONO`、
  `ENCODING_PCM_16BIT`，每次 `READ_BLOCKING` 读 640 个采样；不写文件。
- **电平**：对每帧计算 `sqrt(mean(sample²))/32768`，UI 侧做衰减和 6 倍显示增益。
- **扫码**：`ScanContract` + `ScanOptions`，只扫二维码；`ScanOptions.setPrompt` 为中文。
- **配对持久化**：`PairingStore` 同时维护 `denyCount`，让「连续 3 次拒绝后清除」在重启后仍生效。
- **不引入 DI**：ViewModel 直接 new `PairingStore` / `TapSayClient` / `NsdDiscovery` / `AudioCapture`。

## 7. 快速排查

| 现象 | 建议 |
| --- | --- |
| Sync 报 Gradle 下载失败 | 检查网络/代理；确认 `gradle-wrapper.properties` 指向 8.7 |
| AGP 提示 compileSdk 35 未测试 | 已在 `gradle.properties` 设置 `android.suppressUnsupportedCompileSdk=35`；属预期警告 |
| 一直「正在连接」 | 看状态行下面那行地址（如 `192.168.100.120:47654`）和它下面的失败原因；先确认手机和电脑在同一 Wi-Fi 网段 |
| 连接被拒绝 | 电脑防火墙放行端口；确认电脑端「手机麦克风」已启用 |
| 扫码地址连不上，自动发现也没找到 | 路由器可能屏蔽多播/AP 隔离；改用手动输入地址 |
| 自动发现到的地址连不上 | 电脑有 VPN 网卡时旧版本会广播错地址；现在只广播私有 IPv4，若仍出现请贴出电脑日志里 `mDNS advertises` 那一行 |
| 有电平但没上屏 | 电脑端识别服务配置问题，不是手机端 |
| 声音断续 | 检查 Wi-Fi 信号和 2.4/5 GHz 漫游；客户端在发送队列积压时会主动丢弃音频帧 |
| 重新生成密钥后无法连接 | 手机端连续 3 次被拒后会清配对；也可以重新扫码 |
| 换网络后连不上 | 电脑 IP 变了就重新扫码；或点「手动输入地址」直接填新的 IP |

更完整的电脑端协议见 [`protocol.md`](protocol.md)。
