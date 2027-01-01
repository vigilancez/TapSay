# TapSay 识别服务与 AI 整理配置指南

TapSay 不绑定任何自有账号，所有凭证仅保存在你的本机 `%APPDATA%\TapSay\config.json` 中，直接请求你选择的模型服务商或本地模型。

---

## 1. 豆包模型（火山引擎，默认推荐）

1. 打开 [火山引擎语音技术控制台](https://console.volcengine.com/speech/new/overview)，登录并开通 **豆包流式语音识别大模型（Seed-ASR 2.0 / SAUC）**。
2. 在控制台的「API Key 管理」中创建一个新的 API Key（对应请求头 `X-Api-Key`）。
3. 打开 TapSay → **识别服务** → 选择 **豆包模型**，按需选择识别模式（默认推荐 **`Seed-ASR 2.0 双向流式`** `bigmodel_async`，追求极致整句精度可切 **`Seed-ASR 2.0 高精度整句`** `bigmodel_nostream`），粘贴 API Key 并点击右下角 **保存**。
4. **高级选项说明**：
   - **资源 ID**：默认 `volc.seedasr.sauc.duration`（Seed-ASR 2.0 按时长计费），个人用户一般无需修改。
   - **WebSocket**：由上方识别模式自动同步，一般无需手动修改。
   - **二遍识别精修（`enable_nonstream`，默认开启）**：仅对 `Seed-ASR 2.0 双向流式` 生效，说话时照常出实时字幕，停顿或说完后由非流式大模型自动二遍精修，兼顾速度与准确率（无额外费用）。
   - **语义顺滑（`enable_ddc`，默认关闭）**：豆包模型内置轻量顺句（**0 额外延迟、0 额外费用**），自动过滤「呃、啊、那个」和无意义重复；与左侧「AI 整理」（DeepSeek 等大模型重度改写）可按需搭配。

---

## 2. 千问模型（阿里云百炼）

1. 打开 [阿里云百炼控制台](https://bailian.console.aliyun.com/)，登录并开通语音识别模型权限。
2. 在右上角或左侧「API-KEY 管理」中创建并复制你的 `sk-...` API Key。
3. 打开 TapSay → **识别服务** → 选择 **千问模型**，按需选择模型版本（默认推荐 **`Qwen 3.1 语音消息`** `qwen-audio-3.1-asr-flash-message`，另可一键切换 `Qwen 4 实时流式` 与 `Qwen 3.1 实时流式`），粘贴 API Key 并点击 **保存**。
4. **高级选项说明**：
   - **工作区 ID（选填）**：默认**留空**即可（自动走对应地域通用网关，例如北京 `dashscope.aliyuncs.com`）；仅在使用子业务空间或提示 404 时再填写。
   - **区域**：支持百炼全部 6 个地域（华北2 北京 / 新加坡 / 美国 弗吉尼亚 / 德国 法兰克福 / 中国香港 / 日本 东京）。
   - **VAD / 断句静音**：默认 `near_meeting_16k` + `800 ms`，日常口述开箱即用；笔记本内置麦或离麦较远时可切为远场 `far_field_meeting_16k`。
   - **语音消息模式开启实时字幕预览**（`intermediate_result_enabled`，默认关闭）：`Qwen 3.1 语音消息` 默认说话时不显示实时字幕、松手后 1~2 秒直接出完整句子；勾选后说话期间也能边说边看实时预览。
   - **去除口语赘词与自我纠正（轻量顺句）**（`disfluency_removal_enabled`，默认关闭）：模型原生轻量级顺句（**0 额外延迟、0 额外费用**），只做去「嗯、啊、那个」、去重复结巴与口误纠正；与左侧独立的 **「AI 整理」** 分工明确——前者是**轻量原话顺句**，后者（DeepSeek 等大模型）是**重度改写、调整语气、提炼要点清单**，两者可按需搭配使用。

---

## 3. Gemini 实时流式（Google AI Studio）

1. 打开 [Google AI Studio API Key](https://aistudio.google.com/apikey)，登录并创建 `AIza...` API Key（支持免费额度）。
2. 打开 TapSay → **识别服务** → 选择 **Gemini**，选择转写模式（默认 **`逐字原话 (VERBATIM)`**，如需模型自动去口语赘词与合并口误纠正可切 **`智能顺句 (SMART)`**），粘贴 API Key 并点击 **保存**。
3. **高级选项说明**：
   - **自定义模型 ID**：默认 `gemini-transcribe-live-1`（Google 官方实时语音转写 Live 模型，支持 88 语种，自动联动「自定义热词」）。
   - **语种提示**：留空自动识别 88 语种；也可填 BCP-47 列表（如 `zh-CN,en-US`）。
   - **自定义接口地址**：留空直连 `generativelanguage.googleapis.com`，也可填自建反代地址；如需走本地代理，请在左侧 **「网络配置」** 统一开启全局代理。

---

## 4. Deepgram 实时流式（Nova-3）

1. 打开 [Deepgram 控制台](https://console.deepgram.com/)，注册（新账号自带试用额度）并创建 API Key。
2. 打开 TapSay → **识别服务** → 选择 **Deepgram**，选择模型版本（默认推荐 **`Nova-3 多语种`**，原生支持中英混说与 `keyterm` 热词；老版本可选 **`Nova-2 通用`**），粘贴 API Key 并点击 **保存**。
3. **高级选项说明**：
   - **语言**：默认 `multi`（多语种自动混说），也可固定为 `zh-CN`、`en-US` 等。
   - **智能标点与数字格式化（`smart_format`，默认开启）**：自动加标点并规范化数字/日期。
   - **自定义 WebSocket**：留空直连 `wss://api.deepgram.com/v1/listen`；如需走本地代理，请在左侧 **「网络配置」** 统一开启全局代理。

---

## 5. OpenAI 兼容（Groq / OpenAI / 本地服务）

一键预设覆盖 **Groq 极速（`whisper-large-v3-turbo`，免费额度充裕且松手约 0.4 秒出字）**、**OpenAI（`gpt-4o-mini-transcribe`）**，以及本地部署的 **whisper.cpp server**、**faster-whisper-server**、**Speaches**、**FunASR OpenAI 包装服务**：

1. 在 TapSay → **识别服务** → 选择 **OpenAI 兼容**，点击顶部预设按钮（`Groq 极速` / `OpenAI` / `本地服务`）自动填入 Base URL 与推荐模型。
2. 填入对应 API Key（本地服务通常可留空），点击 **保存** 即可。TapSay 会自动向 `{Base URL}/audio/transcriptions` 上传 16 kHz WAV，并将「自定义热词」作为 `prompt` 一并发送。

---

## 6. AI 整理（可选 · 重度大模型润色）

> **与千问内置「去除口语赘词」的区别**：千问高级选项里的「去除口语赘词与自我纠正」是识别模型顺手做的**轻量版顺句**（零额外延迟，只去语气词和重复）；这里的「AI 整理」会调用独立的外部大语言模型（如 DeepSeek）做**重度版整理**（可改写为正式书面语、提炼要点清单、按自定义提示词重排结构），通过独立触发键按需调用。

1. 打开 TapSay → **AI 整理**，勾选 **启用 AI 整理**，按习惯决定是否启用 **键盘触发键**：
   - **关闭「启用键盘触发键」（仅外设模式）**：不占用任何键盘 AI 快捷键（`右 Ctrl` 彻底释放、主触发键保持纯语音输入），专供手机麦克风「AI 整理说话」、TapSay Deck 硬件控制器「AI 键」及「识别历史」重新整理触发。
   - **开启 → 独立触发键（默认）**：使用专用快捷键（默认 `右 Ctrl`），并可单独设置 `仅按住说话` / `仅点击开关` / `混合模式`。
   - **开启 → 合并到主触发键**：直接按主触发键（如 `右 Alt`）即自动 AI 整理，彻底释放 `右 Ctrl`，按键手感自动跟随「触发与录音」里的触发模式；TapSay Deck 硬件「声波键」仍保持纯语音输入。
2. 选择 **DeepSeek**（默认 Base URL `https://api.deepseek.com`，默认模型 `deepseek-flash`）或 **OpenAI 兼容** 接口，填入 API Key。
3. 点击 **测试连接** 确认返回正常，按需选择内置风格或点击 **+ 新增风格** 创建自定义润色提示词，点击 **保存** 即可。

---

## 7. 网络配置（全局代理）

如果使用 **Gemini**、**Deepgram**、**Groq / OpenAI** 或检查 GitHub 更新需要走本地代理，可在设置页左侧 **「网络配置」** 中统一开启：

1. 勾选 **启用全局代理**，选择代理协议（**HTTP** 或 **SOCKS5**，均支持全链路 WebSocket 与 HTTP 请求以及 `账号:密码@主机:端口` 认证）。
2. 填入本地代理地址（如 `127.0.0.1:7890` 或 `127.0.0.1:1080`；直接粘贴带 `http://` / `socks5://` 前缀的地址会自动识别协议），点击 **测试代理** 确认连通后点击 **保存**。
3. 指向本机（`127.0.0.1`、`localhost`、`[::1]`）的本地识别/大模型服务（如 whisper.cpp、Ollama）始终自动直连绕过代理；TapSay 不会自动读取 Windows 系统代理，完全由该开关显式控制。

---

## 8. 首次运行遇到 Windows SmartScreen 提示

TapSay 为开源免费软件，目前尚未购买商业代码签名证书。从浏览器下载后首次运行可能会触发 Windows Defender SmartScreen 蓝色提示：

- 点击弹窗中的 **更多信息（More info）** → **仍要运行（Run anyway）** 即可正常启动。
- 如需核验安装包完整性，可从 [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest) 下载对应版本的 `SHA256SUMS.txt` 进行校验。
