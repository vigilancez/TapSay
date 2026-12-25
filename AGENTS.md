# AGENTS.md

## 构建与发布规则

- **可执行文件要跟着代码走**：每次改完 Windows 端代码，都要跑一次
  `cd windows/src-tauri && cargo build --release`，保证 `target/release/tapsay.exe`
  始终是最新代码编出来的。Android 端同理，验证用的 debug 包该编就编、该装就装。
- **改动同步设计文档**：每次新增功能、修改架构或调整关键行为后，都要同步更新
  `tapsay_design.md`，保证设计文档与当前实现一致。
- **不要自动打发布包**：`dist/` 里的 zip / APK / `SHA256SUMS.txt` 只在用户明确要求时才重新生成
  （例如「重新出个包」「打一版」）。平时 `dist/` 保持上一次显式打包的版本，也不用顺手同步版本号。
- 用户要发布包时，按 `README.md` 的「打包发布」一节执行：exe 改名 `TapSay.exe`、连同使用说明压成
  `dist/TapSay-<版本>-win64.zip`；`gradle assembleRelease` 的产物复制为 `dist/TapSayMic-<版本>.apk`；
  最后重算 `dist/SHA256SUMS.txt`。

## 冒烟测试

- `windows/tools/e2e.ps1` 会重写 config、清空历史、重新生成配对密钥，**必须**跑在它自己创建的
  `%TEMP%\tapsay-e2e` 临时 profile 上，绝不允许指向真实的 `%APPDATA%\TapSay`。
- 测试用的桩服务是 `windows/tools/stub_asr.ps1`（OpenAI 兼容，固定返回一句话），不需要任何云端凭证。
