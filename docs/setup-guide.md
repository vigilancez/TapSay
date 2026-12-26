# TapSay 识别服务与 AI 整理配置指南

TapSay 不绑定任何自有账号，所有凭证仅保存在你的本机 `%APPDATA%\TapSay\config.json` 中，直接请求你选择的模型服务商或本地模型。

---

## 1. 豆包流式语音识别（火山引擎）

1. 打开 [火山引擎语音技术控制台](https://console.volcengine.com/speech/new/overview)，登录并开通 **豆包流式语音识别大模型（SAUC）**。
2. 在控制台的「API Key 管理」中创建一个新的 API Key（对应请求头 `X-Api-Key`）。
3. 打开 TapSay → **识别服务** → 选择 **豆包流式语音识别**，粘贴 API Key 并点击右下角 **保存**。
4. **高级选项说明**：
   - **资源 ID**：默认 `volc.seedasr.sauc.duration`（按小时/时长计费套餐）；如果你开通的是按并发计费套餐，改为 `volc.seedasr.sauc.concurrent`。
   - **WebSocket**：默认 `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async`，一般无需修改。

---

## 2. 千问 Qwen-ASR（阿里云百炼）

1. 打开 [阿里云百炼控制台](https://bailian.console.aliyun.com/)，登录并开通语音识别模型权限。
2. 在右上角或左侧「API-KEY 管理」中创建并复制你的 `sk-...` API Key。
3. 打开 TapSay → **识别服务** → 选择 **千问 Qwen-ASR**，粘贴 API Key 并点击 **保存**。
4. **高级选项说明**：
   - **工作区 ID**：默认**留空**即可（自动走阿里云百炼通用网关 `dashscope.aliyuncs.com`）；仅在使用子业务空间或控制台提示 404 时再填写工作区 ID。
   - **区域**：国内账号默认「华北2（北京）」；国际站账号可切换到新加坡。
   - **VAD / 断句静音**：默认 `near_meeting_16k` + `800 ms`，日常口述开箱即用。

---

## 3. 本地 / 其他（OpenAI 兼容接口）

适合本地部署 **whisper.cpp server**、**faster-whisper-server**、**Speaches**、**FunASR OpenAI 包装服务** 或远程 OpenAI Whisper 兼容网关：

1. 在 TapSay → **识别服务** → 选择 **本地 / 其他**。
2. 填入 **Base URL**（例如 `http://127.0.0.1:8080/v1`，TapSay 会自动向 `{Base URL}/audio/transcriptions` 上传 16 kHz WAV）。
3. 本地服务通常无需 API Key，留空即可；按你的服务端要求填写模型名（如 `whisper-1` 或 `large-v3-turbo`）和语言（如 `zh`）。

---

## 4. AI 整理（可选）

1. 打开 TapSay → **AI 整理**，勾选启用，并可自定义专用触发键（默认 `右 Ctrl`，避免影响主触发键 `右 Alt` 的零延迟体验）。
2. 选择 **DeepSeek**（默认 Base URL `https://api.deepseek.com`，默认模型 `deepseek-flash`）或 **OpenAI 兼容** 接口，填入 API Key。
3. 点击 **测试连接** 确认返回正常，按需选择内置风格或点击 **+ 新增风格** 创建自定义润色提示词，点击 **保存** 即可。

---

## 5. 首次运行遇到 Windows SmartScreen 提示

TapSay 为开源免费软件，目前尚未购买商业代码签名证书。从浏览器下载后首次运行可能会触发 Windows Defender SmartScreen 蓝色提示：

- 点击弹窗中的 **更多信息（More info）** → **仍要运行（Run anyway）** 即可正常启动。
- 如需核验安装包完整性，可从 [GitHub Releases](https://github.com/vigilancez/TapSay/releases/latest) 下载对应版本的 `SHA256SUMS.txt` 进行校验。
