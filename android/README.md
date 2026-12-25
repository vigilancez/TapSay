# TapSay 安卓麦克风

TapSay 的安卓端只做一件事：把手机变成电脑的无线麦克风。音频在本机采集后用 AES-256-GCM
加密，通过局域网 WebSocket 推给 Windows 端；识别、悬浮条和文字上屏全部在电脑上完成。

- Kotlin + Jetpack Compose（Material 3）
- minSdk 26 / targetSdk 35 / compileSdk 35
- Gradle 8.7、AGP 8.5.2、Kotlin 2.0.20、Compose BOM 2024.09.02
- 依赖只有 OkHttp、zxing-android-embedded 和 AndroidX

## 环境要求

| 工具 | 版本 |
| --- | --- |
| Android Studio | Ladybug (2024.2.1) 或更新 |
| JDK | 17（Android Studio 自带即可） |
| Android SDK | Platform 35、Build-Tools 35 |
| 安卓设备 | Android 8.0（API 26）或更新 |

## 打开与构建

1. Android Studio → **File → Open**，选择 `C:\Projects\TapSay\android`（不是仓库根目录）。
2. 等 Gradle Sync 完成。首次同步时 Android Studio 会按
   `gradle/wrapper/gradle-wrapper.properties` 下载 Gradle 8.7，并生成 `local.properties`。
3. **Build → Build Bundle(s) / APK(s) → Build APK(s)**。
4. APK 输出：`app/build/outputs/apk/debug/app-debug.apk`。
5. 安装到手机：
   ```powershell
   adb install -r app\build\outputs\apk\debug\app-debug.apk
   ```

> 仓库里只有 `gradle-wrapper.properties`，没有 `gradle-wrapper.jar` / `gradlew`（生成它们需要本机
> 有 Gradle 或 Android Studio 的 wrapper 任务）。Android Studio 自己会下载对应的 Gradle 发行版，
> 所以 IDE 内构建不受影响。若要在命令行使用 `gradlew`，先在项目里执行一次
> `gradle wrapper --gradle-version 8.7`，或用 Android Studio 的 Gradle 面板运行 `wrapper` 任务。

首次启动需要授予「录音」权限；扫码时 zxing 会再申请相机权限。

## 签名与发布

Debug 包用 `~/.android/debug.keystore` 签，够日常调试；对外发布用独立的 release 签名：

| 文件 | 说明 |
| --- | --- |
| `keystore/tapsay-release.jks` | 自签名 keystore（PKCS12，别名 `tapsay`，有效期 10000 天） |
| `keystore.properties` | 密码与别名，`storeFile` 相对 `android/` 根目录 |

两者都在 `.gitignore` 里，**别提交，也别丢**——keystore 一旦丢失，已经装过这个包的用户就无法覆盖升级，只能卸载重装。

`app/build.gradle.kts` 会读 `keystore.properties` 给 release 配置签名；文件不存在时 release 产出 unsigned 包而不是报错。

```powershell
cd android
gradle assembleRelease           # 或 Studio 里 Build > Generate Signed Bundle / APK
# 产物：app\build\outputs\apk\release\app-release.apk
```

注意：debug 包和 release 包签名不同，从 debug 版切换到 release 版**必须先卸载**（`adb uninstall com.tapsay.mic`），
配对信息会一起清掉，需要重新扫码。

## 配对与使用

1. 电脑端 TapSay：设置 → 手机麦克风 → 启用，页面上会出现二维码（含 IP、端口、pair id 和
   32 字节密钥）。
2. 手机与电脑连同一个 Wi-Fi。关闭路由器的「AP 隔离 / 客户端隔离」，否则两台设备互相不可见。
3. 打开 App → 右上角「设置」→「配对 → 扫码配对」，扫电脑上的二维码。
4. 状态变成 **已连接**，并显示电脑名后即可使用。

主界面只保留状态、电平条、大按钮和设置入口；扫码/手动输入地址都在设置页里。没配对时主界面会提示
「还没有配对电脑」，点一下就能跳到设置。

## 设置页

| 分组 | 内容 |
| --- | --- |
| 配对 | 当前连接状态；已配对电脑的列表（名称、地址、当前标记、删除）；扫码配对、手动输入地址 |
| 外观 | 跟随系统 / 明亮 / 暗色，立即生效并写入 `ui` SharedPreferences |
| 关于 | 版本号与一句话说明 |

## 多台电脑

配对过的电脑会全部记住（`DeviceStore`，存在 `pairing` SharedPreferences 的 `devices` JSON 数组里）。
**有两台及以上时**首页顶部出现一排标签，点一下就切换；只有一台时标签行整个隐藏：

- **单活**：同一时刻只保持一条连接，切走时先断开旧的再连新的（约 0.2–0.5 秒）；
- 标签上的圆点：绿色=已连接，红色=当前设备但连不上，灰色=未选中的设备；
- 默认连**最近使用**的那台（`lastUsedAt` 倒序）；
- 当前设备连不上时**不会**自动切到别的设备，只在状态里提示，等你点；
- 长列表在标签行里横向滚动；删除设备在「设置 → 配对」里。

旧版本只存一条配对（`host`/`port`/`pairId`/`secret`），首次启动会自动迁移成列表里的第一台设备。

主题在 `ui/Theme.kt` 里有两套 Material 3 配色；`UiPrefs` 记住选择，`MainActivity` 用它决定
`TapSayTheme(darkTheme = …)`，同时切换状态栏/导航栏图标的明暗，避免亮色下白字看不见。

大按钮的操作与电脑端一致：

| 操作 | 效果 |
| --- | --- |
| 按住按钮说话，松开 | 录音期间持续推流；松开后电脑上屏 |
| 按住时**向上滑**（越过约 72dp），再松开 | 取消本次录音：按钮变红显示「松开取消 / 不会上屏」，电脑端收到取消指令，一个字都不会打出来 |
| 轻点按钮（< 300 ms） | 锁定录音（按钮显示「已锁定」），再轻点一次结束并上屏 |
| 锁定状态下向上滑 | 同样取消，不上屏 |
| 录音时离开 App / 锁屏 | 自动结束本次录音 |

录音时按钮上方有实时电平条和已录秒数。App 在前台期间屏幕保持常亮。

上滑取消走的是协议里的 `KIND_CANCEL`（见 [protocol.md](../docs/protocol.md)），电脑端会整段丢弃这次会话，
不会把已经识别到一半的文字打出来。

### 连接与重连

配对成功后，`host` / `port` / `pairId` / `secret` 会保存在名为 `pairing` 的 SharedPreferences 里。
下次打开 App 会：

1. 先直连保存的地址（扫码时电脑报给它的那个）；
2. 直连失败才启动 mDNS 浏览 `_tapsay._tcp.`，TXT 的 `id` 与保存的 pairId 一致才采用；地址只接受私有 IPv4
   和 Tailscale 的 `100.64/10`（电脑可能把广播地址切成 tailnet 地址）；
3. 自动完成 HMAC 握手，无需再次扫码。

**锁屏 / 切后台**：`ON_STOP` 会主动关闭 socket（不在后台吊着一个迟早会死的连接，省电、也没有常驻通知）。
**回到前台**（解锁、切回 App）触发 `ON_START`，`MainViewModel.onForeground()` **只尝试一次**重连。

**没有自动重试循环**：一次连接失败就停在「连接断开」，把原因显示出来，等你手动点大按钮「重新连接」或点别的设备标签。
也就是说 App 不会在后台反复重试、也不会按退避节奏一直敲同一台电脑。

电脑 IP 变了（DHCP 续租）时，那唯一一次尝试会先直连、失败再走 mDNS 兜底，通常仍能自动跟上。

### 手动输入

「手动输入地址」用于 mDNS 不工作或二维码丢失的情况，需要电脑端显示的 IP、端口和 base64url
密钥。pair id 会在握手时从电脑的 `hello` 消息里取得并在认证成功后保存。

### 电脑正在别处录音

如果电脑端正在用本机麦克风（或另一台手机）录音，会返回 `{"t":"busy"}`。App 会提示
「电脑正在别处录音」，本次录音不会推流；等电脑空闲后再按一次即可。

### 配对被拒绝

电脑持续返回 `deny`（例如电脑端重新生成了密钥）时，App 会累计拒绝次数，连续 3 次后清除本地
配对信息并提示重新扫码。重新扫码会把计数清零。

## 故障排查

| 现象 | 检查 |
| --- | --- |
| 一直「未配对」 | 还没扫码/手动配对，或配对信息已被清除 |
| 「无法连接电脑，请检查 IP 和端口」 | 手机与电脑是否同一网段；Windows 防火墙是否放行 TapSay 的端口；电脑端是否启用了手机麦克风 |
| 连接后立即断开 | 路由器 AP 隔离；电脑端服务重启过；换用二维码里的新 IP |
| 扫码提示二维码无效 | 只支持 `tapsay://pair?v=1&...` 格式；确认扫的是 TapSay 的配对码 |
| 一直「正在连接」后超时 | mDNS 被路由器屏蔽时用「手动输入地址」；检查 IP 是否变化 |
| 提示「电脑正在别处录音」 | 电脑端正在录音，等它结束后重试 |
| 有电平但没有文字 | 手机有在推流，问题在电脑端识别服务；看电脑端日志/凭证 |
| 没有电平 | 检查录音权限、手机是否被其他 App 占用麦克风 |
| 扫码黑屏 | 相机权限被拒绝，去系统设置里允许；或改用手动输入 |
| 电脑端能看到手机但认证失败 | 重新扫码；密钥可能已在电脑端轮换 |

局域网内使用明文 `ws://`，所以 Manifest 里开启了 `usesCleartextTraffic`；这是设计选择，音频与
控制帧本身是加密的。协议细节见 [`../docs/android.md`](../docs/android.md) 和
[`../docs/protocol.md`](../docs/protocol.md)。

## 源码结构

```
app/src/main/java/com/tapsay/mic/
  MainActivity.kt       Activity、屏幕常亮、Compose 入口
  MainViewModel.kt      状态机：连接、录音、配对、mDNS、UI 状态
  TapSayClient.kt      WebSocket、HMAC 认证、AES-GCM 音频分帧、会话状态
  AudioCapture.kt       AudioRecord 16 kHz 单声道采集线程 + RMS
  PairingStore.kt       二维码解析与 SharedPreferences 持久化
  NsdDiscovery.kt       NsdManager 浏览/解析 _tapsay._tcp.
  Crypto.kt             HMAC-SHA256、base64url 工具
  ui/MainScreen.kt      主界面、大按钮手势、电平条、手动输入对话框
  ui/Theme.kt           Material 3 明暗主题
```

## 图标

启动图标与 Windows 端同源，由仓库根的 `tools/make_icon.py` 一次画出两端的资产。
现在的设计是纯灰阶：深灰圆角方块 + 白色粗体 **V** + 三根声波竖条（和设置页的纯灰阶界面一致）。
它同时生成：

- `res/drawable-{m,h,xh,xxh,xxxh}dpi/ic_launcher_foreground.png` —— 自适应图标前景，只有 V + 声波，透明底，图形居中占 60/108dp；
- `res/drawable/ic_launcher_background.xml` —— 深灰渐变背景（`#353535 → #161616`，与图标底色一致）；
- `res/mipmap-{...}dpi/ic_launcher.png` —— 给不认自适应图标的场合的方形兜底图标；
- `mipmap-anydpi-v26/ic_launcher.xml` 里的 `<monochrome>` 也指向同一份前景，Android 13+ 的取色主题图标会自动用它。

改了图标设计后重新生成（Windows 图标集、侧栏 logo、安卓资产一起更新）：

```powershell
cd C:\Projects\TapSay
python tools\make_icon.py
```
