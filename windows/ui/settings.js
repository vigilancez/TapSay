// Settings window logic. Plain DOM, no framework, no build step.
const I18N = window.TAPSAY_I18N;
const T = (zh, en) => (I18N ? I18N.t(zh, en) : zh);
const KN = (name) => (I18N ? I18N.keyName(name) : name);

const TITLE_ZH = {
  asr: ["识别服务", "豆包 / 千问 / Gemini / Deepgram / OpenAI 兼容"],
  recording: ["触发与录音", "热键、触发模式与麦克风"],
  text: ["文本处理", "标点、空白与识别热词"],
  ai: ["AI 整理", "独立触发键 · DeepSeek / OpenAI 兼容模型润色"],
  phone: ["手机麦克风", "把安卓手机当成无线麦克风"],
  hardware: ["硬件控制器", "TapSay Deck USB 旋钮与三键自定义"],
  general: ["常规设置", "界面语言、运行权限、远程兼容与开机自启"],
  history: ["识别历史", "最近上屏的文字"],
  backup: ["数据备份", "导出与导入应用设置、API Key、热词和历史"],
  network: ["网络配置", "全局代理设置（统一作用于云端服务，自动绕过本机）"],
  appearance: ["个性化", "悬浮气泡排版形态、音量动效样式与实时预览"],
  about: ["关于", "版本、数据目录与用法"],
};
const TITLE_EN = {
  asr: ["ASR Service", "Doubao / Qwen / Gemini / Deepgram / OpenAI-Compatible"],
  recording: ["Trigger & Mic", "Hotkey, trigger mode & microphone"],
  text: ["Post-Process", "Punctuation, output mode & hotwords"],
  ai: ["AI Polish", "Secondary hotkey · DeepSeek / OpenAI-compatible"],
  phone: ["Phone Mic", "Use your Android phone as a wireless mic"],
  hardware: ["Hardware Deck", "TapSay Deck USB knob & 3-key customization"],
  general: ["General", "Language, privileges, remote compat & startup"],
  history: ["History", "Recently inserted transcripts"],
  backup: ["Backup", "Export & import settings, API keys, hotwords & history"],
  network: ["Network", "Global proxy settings (shared by cloud services, bypasses localhost)"],
  appearance: ["Personalization", "Floating capsule layout, audio visualizer & live preview"],
  about: ["About", "Version, data folder & usage"],
};
let activeTab = "history";
function titleOf(tab) {
  const map = I18N && I18N.isEn() ? TITLE_EN : TITLE_ZH;
  return map[tab] || TITLE_ZH[tab];
}

/** Sample used by the "填示例" button: exercises replacement and number protection. */
function previewSample() {
  return T(
    "中午吃西红柿炒蛋还是红烧肉？顺便帮我带杯咖啡。",
    "Let's grab lunch at 12:30, and maybe coffee after?"
  );
}

/** Theme button toggles between dark and light. */
const THEME_CYCLE = ["dark", "light"];
let themeMode = "dark";

function applyTheme(resolved) {
  document.documentElement.dataset.theme = resolved === "light" ? "light" : "dark";
}

const ICON_MOON_SVG =
  '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>';
const ICON_SUN_SVG =
  '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><line x1="12" y1="2" x2="12" y2="4.5"/><line x1="12" y1="19.5" x2="12" y2="22"/><line x1="4.93" y1="4.93" x2="6.7" y2="6.7"/><line x1="17.3" y1="17.3" x2="19.07" y2="19.07"/><line x1="2" y1="12" x2="4.5" y2="12"/><line x1="19.5" y1="12" x2="22" y2="12"/><line x1="4.93" y1="19.07" x2="6.7" y2="17.3"/><line x1="17.3" y1="6.7" x2="19.07" y2="4.93"/></svg>';

function renderThemeButton() {
  const btn = $("btnTheme");
  if (!btn) return;
  const isLight = themeMode === "light";
  btn.innerHTML = isLight ? ICON_SUN_SVG : ICON_MOON_SVG;
  const tip = isLight
    ? T("当前明亮模式，点击切换暗色模式", "Light mode — switch to dark mode")
    : T("当前暗色模式，点击切换明亮模式", "Dark mode — switch to light mode");
  btn.title = tip;
  btn.setAttribute("aria-label", tip);
}

function paintLanguage(cfg, rt) {
  const pref = (cfg && cfg.language) || "system";
  const resolved = (rt && rt.language) || (pref === "en" ? "en" : "zh");
  document.querySelectorAll("#langChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.lang === pref);
  });
  if (I18N) {
    I18N.applyDomLanguage(resolved);
  }
  const pair = titleOf(activeTab);
  if (pair) {
    $("paneTitle").textContent = pair[0];
    $("paneHint").textContent = pair[1];
  }
}

const $ = (id) => document.getElementById(id);
const api = window.__TAURI__;
const invoke = (cmd, args) => api.core.invoke(cmd, args);

// ------------------------------------------------------------------ title bar
// The window is undecorated; these buttons and the drag region replace the native caption.
const appWindow = api.window && api.window.getCurrentWindow ? api.window.getCurrentWindow() : null;

let state = null;
let dirty = false;
let saving = false;
let forceClosing = false;

function updateSaveButton() {
  const btn = $("btnSave");
  if (!btn) return;
  if (saving) {
    btn.textContent = T("保存中…", "Saving…");
  } else if (dirty) {
    btn.textContent = T("保存 *", "Save *");
  } else {
    btn.textContent = T("保存", "Save");
  }
}

function showUnsavedModal() {
  const modal = $("unsavedModal");
  if (!modal) return;
  modal.hidden = false;
  $("btnUnsavedSave")?.focus();
}

function hideUnsavedModal() {
  const modal = $("unsavedModal");
  if (modal) modal.hidden = true;
}

function requestWindowClose() {
  if (!appWindow) return;
  if (dirty && !forceClosing) {
    showUnsavedModal();
    return;
  }
  forceClosing = true;
  appWindow.close().catch(() => {});
}

if (appWindow) {
  $("winMin").addEventListener("click", () => appWindow.minimize().catch(() => {}));
  $("winMax").addEventListener("click", () => appWindow.toggleMaximize().catch(() => {}));
  $("winClose").addEventListener("click", () => requestWindowClose());

  if (appWindow.onCloseRequested) {
    appWindow
      .onCloseRequested((event) => {
        if (dirty && !forceClosing) {
          event.preventDefault();
          showUnsavedModal();
        }
      })
      .catch(() => {});
  }

  // Edge grips: the undecorated window does not resize by itself on Windows.
  document.querySelectorAll(".rz").forEach((handle) => {
    handle.addEventListener("mousedown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      appWindow.startResizeDragging(handle.dataset.dir).catch(() => {});
    });
  });
} else {
  document.querySelector(".titlebar").style.display = "none";
}

$("btnUnsavedCancel")?.addEventListener("click", hideUnsavedModal);
$("unsavedModal")?.addEventListener("click", (event) => {
  if (event.target === $("unsavedModal")) hideUnsavedModal();
});
$("btnUnsavedDiscard")?.addEventListener("click", () => {
  dirty = false;
  forceClosing = true;
  hideUnsavedModal();
  if (appWindow) appWindow.close().catch(() => {});
});
$("btnUnsavedSave")?.addEventListener("click", async () => {
  const btn = $("btnUnsavedSave");
  if (btn) btn.disabled = true;
  const ok = await save();
  if (btn) btn.disabled = false;
  hideUnsavedModal();
  if (ok) {
    forceClosing = true;
    if (appWindow) appWindow.close().catch(() => {});
  }
});

function toast(message, kind) {
  const el = $("saveStatus");
  el.textContent = message;
  el.className = kind || "";
  if (toast.timer) clearTimeout(toast.timer);
  toast.timer = setTimeout(() => {
    el.textContent = "";
    el.className = "";
  }, 3200);
}

function markDirty() {
  dirty = true;
  updateSaveButton();
}

// ------------------------------------------------------------------ painting

function paintLan(cfg) {
  const auto = state.lan_auto_host || "";
  const addresses = state.lan_addresses || [];
  const saved = cfg.lan_host || "";
  const options = [
    `<option value="">${T("自动", "Auto")}${auto ? T(`（${auto}）`, ` (${auto})`) : ""}</option>`,
  ].concat(
    addresses.map((a) => {
      const named = a.name.toLowerCase();
      const tag = a.kind === "tailscale" && !named.includes("tailscale")
        ? " · Tailscale"
        : a.kind === "other"
          ? T(" · 其他", " · Other")
          : "";
      return `<option value="${escapeAttr(a.ip)}">${escapeHtml(a.ip)}${T(`（${a.name}${tag}）`, ` (${a.name}${tag})`)}</option>`;
    }),
  );
  const select = $("lanAddress");
  select.innerHTML = options.join("");
  // A saved address whose interface has gone away falls back to "自动" in the UI as well.
  select.value = addresses.some((a) => a.ip === saved) ? saved : "";
  updateLanHint();
}

function updateLanHint() {
  const value = $("lanAddress").value;
  const tailscale = value.startsWith("100.");
  $("lanAddressHint").textContent = tailscale
    ? T(
        "手机需要登录同一个 tailnet（Tailscale）才能连上这个地址；切换后已配对的手机要重新扫码。",
        "Your phone must be signed in to the same Tailscale tailnet; paired phones need to re-scan after switching."
      )
    : T(
        "手机需要和电脑在同一个 Wi-Fi；切换地址后已配对的手机需要重新扫码。保存后生效。",
        "Phone and PC must be on the same Wi-Fi; paired phones need to re-scan after switching. Takes effect after saving."
      );
}

function paintAsr(asr) {
  const provider = asr.provider || "doubao";
  document.querySelectorAll("#providerChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.provider === provider);
  });
  document.querySelectorAll(".provider-panel").forEach((panel) => {
    panel.hidden = panel.dataset.for !== provider;
  });
  const titleEl = $("asrPanelTitle");
  if (titleEl) {
    titleEl.textContent =
      provider === "qwen"
        ? T("千问模型（阿里云百炼）", "Qwen Model (Alibaba DashScope)")
        : provider === "gemini"
          ? T("Gemini（Google AI Studio）", "Gemini (Google AI Studio)")
          : provider === "deepgram"
            ? T("Deepgram（实时流式）", "Deepgram (Real-Time Streaming)")
            : provider === "openai"
              ? T("OpenAI 兼容（Groq / OpenAI / 本地）", "OpenAI-Compatible (Groq / OpenAI / Local)")
              : T("豆包模型（火山引擎）", "Doubao Model (Volcengine)");
  }
  const testOut = $("asrTestResult");
  if (testOut && testOut.dataset.provider !== provider) {
    testOut.hidden = true;
    testOut.textContent = "";
    testOut.className = "help asr-test-msg";
    testOut.dataset.provider = provider;
  }

  const doubao = asr.doubao || {};
  $("doubaoKey").value = doubao.api_key || "";
  $("doubaoResource").value = doubao.resource_id || "";
  const dbEp = doubao.endpoint || "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async";
  $("doubaoEndpoint").value = dbEp;
  $("doubaoEnableNonstream").checked = doubao.enable_nonstream !== false;
  $("doubaoEnableDdc").checked = !!doubao.enable_ddc;
  paintDoubaoMode(dbEp);

  const qwen = asr.qwen || {};
  $("qwenKey").value = qwen.api_key || "";
  $("qwenWorkspace").value = qwen.workspace || "";
  $("qwenRegion").value = qwen.region || "cn-beijing";
  $("qwenModel").value = qwen.model || "qwen-audio-3.1-asr-flash-message";
  $("qwenLanguage").value = qwen.language || "";
  $("qwenVad").value = qwen.vad_model || "near_meeting_16k";
  $("qwenSilence").value = qwen.max_sentence_silence || 800;
  $("qwenKeepDialect").checked = !!qwen.keep_dialect;
  $("qwenDisfluencyRemoval").checked = !!qwen.disfluency_removal;
  $("qwenIntermediateResult").checked = !!qwen.intermediate_result;
  paintQwenMode(qwen.model || "qwen-audio-3.1-asr-flash-message");

  const gemini = asr.gemini || {};
  $("geminiKey").value = gemini.api_key || "";
  $("geminiModel").value = gemini.model || "gemini-transcribe-live-1";
  $("geminiLanguage").value = gemini.language || "";
  $("geminiEndpoint").value = gemini.endpoint || "";
  paintGeminiMode(gemini.mode || "VERBATIM", gemini.model || "gemini-transcribe-live-1");

  const deepgram = asr.deepgram || {};
  $("deepgramKey").value = deepgram.api_key || "";
  $("deepgramModel").value = deepgram.model || "nova-3";
  $("deepgramLanguage").value = deepgram.language ?? "multi";
  $("deepgramSmartFormat").checked = deepgram.smart_format !== false;
  $("deepgramEndpoint").value = deepgram.endpoint || "";
  paintDeepgramMode(deepgram.model || "nova-3");

  const openai = asr.openai || {};
  $("openaiBase").value = openai.base_url || "";
  $("openaiKey").value = openai.api_key || "";
  $("openaiModel").value = openai.model || "";
  $("openaiLanguage").value = openai.language || "";
  paintOpenAiPreset(openai.base_url || "");
}

function paintGeminiMode(mode, modelName) {
  const norm = (mode || "VERBATIM").toUpperCase() === "SMART" ? "SMART" : "VERBATIM";
  const m = (modelName || "gemini-transcribe-live-1").trim();
  document.querySelectorAll("#geminiModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.geminiMode === norm);
  });
  const hintEl = $("geminiModeHint");
  if (hintEl) {
    const desc =
      norm === "SMART"
        ? T(
            "智能顺句：边说边出实时字幕，自动去掉口语赘词、合并口误自我纠正，并优化数字日期格式。",
            "Smart mode: live captions while speaking, auto-removing fillers, resolving self-corrections, and formatting numbers/dates."
          )
        : T(
            "逐字原话（默认）：忠实保留原话并实时显示字幕，支持 88 语种、自定义热词与 AI Studio 免费额度。",
            "Verbatim (default): faithful word-for-word live captions across 88 languages with custom vocabulary & AI Studio free tier."
          );
    hintEl.innerHTML = `<code>${escapeHtml(m)}</code> · ${escapeHtml(desc)}`;
  }
}

function paintDeepgramMode(modelName) {
  const m = (modelName || "nova-3").trim();
  document.querySelectorAll("#deepgramModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.deepgramModel === m);
  });
  const hintEl = $("deepgramModeHint");
  if (hintEl) {
    const desc =
      m.toLowerCase().startsWith("nova-2")
        ? T(
            "Nova-2 通用版：老一代稳定流式模型，支持关键词加权（keywords）。",
            "Nova-2 general: proven previous-gen streaming model with keyword boosting."
          )
        : T(
            "海外实时流式标杆（默认推荐）：超低延迟实时字幕，原生支持中英等多语种混说与 keyterm 热词。",
            "Recommended overseas streaming ASR: ultra-low latency live captions with multilingual code-switching & keyterm boosting."
          );
    hintEl.innerHTML = `<code>${escapeHtml(m)}</code> · ${escapeHtml(desc)}`;
  }
}

function paintOpenAiPreset(baseUrl) {
  const b = (baseUrl || "").trim().toLowerCase();
  const active = b.includes("api.groq.com")
    ? "groq"
    : b.includes("api.openai.com")
      ? "openai"
      : b.includes("127.0.0.1") || b.includes("localhost")
        ? "local"
        : "";
  document.querySelectorAll("#openaiPresetChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.openaiPreset === active);
  });
}

function paintDoubaoMode(endpoint) {
  const ep = (endpoint || "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async").trim();
  document.querySelectorAll("#doubaoModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.doubaoEndpoint === ep);
  });
  const hintEl = $("doubaoModeHint");
  if (hintEl) {
    const slug = ep.split("/").pop() || ep;
    let desc;
    if (ep.includes("bigmodel_nostream")) {
      desc = T(
        "流式输入高精度整句：说话期间不显示实时字幕，松手后直接输出最高精度的完整句子。",
        "High-accuracy utterance mode: no live captions while speaking; returns the highest-accuracy final sentence on release."
      );
    } else {
      desc = T(
        "双向流式优化版（默认推荐）：边说边出实时字幕，支持双遍修正，首字延迟最低、响应最跟手。",
        "Optimized bidirectional streaming (Recommended): live captions with dual-pass refinement and lowest latency."
      );
    }
    hintEl.innerHTML = `<code>${escapeHtml(slug)}</code> · ${escapeHtml(desc)}`;
  }
}

function paintQwenMode(modelName) {
  const m = (modelName || "qwen-audio-3.1-asr-flash-message").trim();
  document.querySelectorAll("#qwenModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.qwenModel === m);
  });
  const hintEl = $("qwenModeHint");
  if (hintEl) {
    let desc;
    if (m.includes("message")) {
      desc = T(
        "官方专为语音输入与短口语优化（默认推荐，5 分钟内）：默认不显示实时字幕（可在高级选项中开启），松手后 1~2 秒直接返回完整句子，断句更贴合打字。",
        "Recommended for voice input & short messages (<5 min): live captions are off by default (enable in Advanced); returns the complete sentence ~1–2s after release."
      );
    } else if (m.includes("3.1")) {
      desc = T(
        "3.1 代实时流式：边说边出实时字幕，松手极速上屏（按 Token 计费）。",
        "Qwen 3.1 streaming: live captions while speaking with fast release-to-insert latency (token-based billing)."
      );
    } else {
      desc = T(
        "第四代实时流式：153 语种与多方言精度升级，边说边出实时字幕，按音频秒计费（¥0.00025/秒，末尾静音不计费）。",
        "4th-gen streaming: upgraded accuracy across 153 languages & dialects, live captions, billed per audio second."
      );
    }
    hintEl.innerHTML = `<code>${escapeHtml(m)}</code> · ${escapeHtml(desc)}`;
  }
}

function allAiPresets() {
  const builtins = [
    { id: "daily", label: T("日常润色", "Daily Polish"), builtin: true },
    { id: "formal", label: T("正式书面", "Formal Writing"), builtin: true },
    { id: "bullets", label: T("要点清单", "Bullet Points"), builtin: true },
  ];
  const customs = ((state && state.config && state.config.ai && state.config.ai.custom_presets) || []).map((p) => ({
    id: p.id,
    label: (p.name || "").trim() || T("未命名风格", "Untitled Style"),
    builtin: false,
  }));
  return builtins.concat(customs);
}

function presetLabelOf(id) {
  if (!id) return "";
  const hit = allAiPresets().find((p) => p.id === id);
  if (hit) return hit.label;
  if (id === "custom") return T("自定义", "Custom");
  return "";
}

function paintAiTriggerMode(cfg) {
  const ai = cfg || {};
  const kbOn = ai.keyboard_enabled !== false;
  const m = ai.trigger_mode === "shared" ? "shared" : "dedicated";
  const pm = ai.press_mode === "toggle" || ai.press_mode === "hybrid" ? ai.press_mode : "hold";

  const kbCheck = $("aiKeyboardEnabled");
  if (kbCheck) kbCheck.checked = kbOn;
  const periHint = $("aiPeripheralOnlyHint");
  if (periHint) periHint.hidden = kbOn;
  const kbWrap = $("aiKeyboardConfigWrap");
  if (kbWrap) kbWrap.hidden = !kbOn;

  document.querySelectorAll("#aiTriggerModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.aiTriggerMode === m);
  });
  const dedWrap = $("aiDedicatedWrap");
  if (dedWrap) dedWrap.hidden = m !== "dedicated";

  document.querySelectorAll("#aiPressModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.aiPressMode === pm);
  });

  const hint = $("aiTriggerHint");
  if (hint) {
    const primaryKey = KN((state && state.runtime && state.runtime.hotkey_name) || "右 Alt");
    if (m === "shared") {
      const primaryKbOn = !(state && state.config && state.config.hotkey_enabled === false);
      hint.textContent = primaryKbOn
        ? T(
            `已合并到主触发键（当前：${primaryKey}），不再占用右 Ctrl；按键手感自动跟随「触发与录音」中的触发模式，硬件控制器「声波键」仍保持纯语音输入（失败或超时自动回退原文）。`,
            `Merged into primary key (${primaryKey}), releasing Right Ctrl. Press feel follows Trigger & Mic; Hardware Deck's waveform key stays pure voice input (falls back to raw text on error).`
          )
        : T(
            "你当前在「触发与录音」关闭了键盘触发键（仅外设模式），需重新启用键盘触发键后才会通过键盘触发 AI 整理；硬件「AI 键」与手机端仍可正常触发。",
            "Primary keyboard trigger key is disabled (peripherals-only mode). Re-enable it under Trigger & Mic to trigger AI Polish via keyboard; Hardware Deck AI key and Phone Mic still work."
          );
    } else if (pm === "toggle") {
      hint.textContent = T(
        "独立 AI 键采用「仅点击开关」：按一下开始录音，再按一下结束并经大模型整理上屏（失败或超时自动回退原文，录音中按 Esc 取消）。",
        "Dedicated AI key uses Click to Toggle: press once to start, press again to stop and polish (falls back to raw text on error; Esc cancels)."
      );
    } else if (pm === "hybrid") {
      hint.textContent = T(
        "独立 AI 键采用「混合模式」：长按说话松开整理，轻点锁定再按结束（轻点阈值沿用「触发与录音」设置，失败或超时自动回退原文）。",
        "Dedicated AI key uses Hybrid mode: hold to talk & polish, quick tap to lock (reuses tap threshold from Trigger & Mic; falls back to raw text on error)."
      );
    } else {
      hint.textContent = T(
        "独立 AI 键采用「仅按住说话」：按住说话、松开自动经大模型整理上屏（短于 250 ms 误碰自动忽略，失败或超时自动回退原文）。",
        "Dedicated AI key uses Hold to Talk: hold to speak and release to polish (taps under 250 ms are ignored; falls back to raw text on error)."
      );
    }
  }
}

function paintAi(ai) {
  const cfg = ai || {};
  cfg.custom_presets = Array.isArray(cfg.custom_presets) ? cfg.custom_presets : [];
  $("aiEnabled").checked = !!cfg.enabled;
  $("aiHotkeyName").textContent = KN((state.runtime && state.runtime.ai_hotkey_name) || "右 Ctrl");
  paintAiTriggerMode(cfg);

  const provider = cfg.provider === "openai" ? "openai" : "deepseek";
  document.querySelectorAll("#aiProviderChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.aiProvider === provider);
  });
  document.querySelectorAll(".ai-provider-panel").forEach((panel) => {
    panel.hidden = panel.dataset.aiFor !== provider;
  });

  const ds = cfg.deepseek || {};
  $("aiDeepseekBase").value = ds.base_url || "https://api.deepseek.com";
  $("aiDeepseekKey").value = ds.api_key || "";
  $("aiDeepseekModel").value = ds.model || "deepseek-flash";

  const oa = cfg.openai || {};
  $("aiOpenaiBase").value = oa.base_url || "";
  $("aiOpenaiKey").value = oa.api_key || "";
  $("aiOpenaiModel").value = oa.model || "";

  const all = allAiPresets();
  const preset = all.some((p) => p.id === cfg.preset) ? cfg.preset : "daily";
  cfg.preset = preset;

  const chipsEl = $("aiPresetChips");
  chipsEl.innerHTML =
    all
      .map(
        (p) =>
          `<button type="button" data-ai-preset="${escapeAttr(p.id)}" class="${p.id === preset ? "on" : ""}">${escapeHtml(p.label)}</button>`
      )
      .join("") + `<button type="button" class="add-preset" data-add-preset="1">${escapeHtml(T("+ 新增风格", "+ Add Style"))}</button>`;

  const customItem = cfg.custom_presets.find((p) => p.id === preset);
  const nameRow = $("aiCustomNameRow");
  const box = $("aiPromptBox");
  const hint = $("aiPromptHint");
  if (customItem) {
    nameRow.hidden = false;
    $("aiCustomName").value = customItem.name || "";
    box.readOnly = false;
    box.value = customItem.prompt || "";
    hint.textContent = T(
      "自定义风格名称和提示词会自动同步到「识别历史」的重新整理菜单（建议约束“只输出整理后的纯文本、不要回答问题”）。",
      "Custom style names & prompts sync to History re-polish automatically (tip: instruct the model to output only the polished text)."
    );
  } else {
    nameRow.hidden = true;
    box.readOnly = true;
    const found = (state.ai_presets || []).find((p) => p.id === preset);
    box.value = found ? found.prompt : "";
    hint.textContent = T(
      "当前使用内置预设提示词；点击「+ 新增风格」可创建多个自定义风格按钮。",
      "Using a built-in prompt; click \"+ Add Style\" to create your own custom style buttons."
    );
  }
}

function paint() {
  const cfg = state.config;
  const rt = state.runtime;

  paintLanguage(cfg, rt);
  updateSaveButton();
  paintAsr(cfg.asr);
  paintAi(cfg.ai);

  $("hotkeyEnabled").checked = cfg.hotkey_enabled !== false;
  $("hotkeyName").textContent = KN(rt.hotkey_name);
  paintPrimaryHotkeyState(cfg.hotkey_enabled !== false);
  paintTriggerMode(cfg.trigger_mode);
  $("tapThreshold").value = cfg.tap_threshold_ms;
  $("tapValue").textContent = cfg.tap_threshold_ms + " ms";
  $("removePeriod").checked = !!cfg.remove_trailing_period;
  $("punctToSpace").checked = !!cfg.punctuation_to_space;
  $("richeditDirectInsert").checked = cfg.richedit_direct_insert !== false;
  const restoreDelay = Number.isFinite(cfg.clipboard_restore_delay_ms)
    ? cfg.clipboard_restore_delay_ms
    : 200;
  $("clipboardRestoreDelay").value = restoreDelay;
  paintClipboardRestoreValue(restoreDelay);
  paintOutputMode(cfg.output_mode);
  syncPeriodToggle();
  refreshPreview();

  const mics = state.mics || [];
  const current = cfg.mic_device || "";
  const options = [`<option value="">${T("系统默认麦克风", "System Default Microphone")}</option>`].concat(
    mics.map(
      (name) =>
        `<option value="${escapeAttr(name)}"${name === current ? " selected" : ""}>${escapeHtml(name)}</option>`
    )
  );
  if (current && !mics.includes(current)) {
    options.push(
      `<option value="${escapeAttr(current)}" selected>${escapeHtml(current)}${T("（已不存在）", " (missing)")}</option>`
    );
  }
  $("micSelect").innerHTML = options.join("");

  paintHotwords();

  $("btEnabled").checked = !!cfg.bt_enabled;
  const bt = state.bluetooth || {};
  const btStatus = $("btStatus");
  if (bt.error) {
    btStatus.textContent = T("启动失败：", "Failed to start: ") + bt.error;
    btStatus.className = "help error";
  } else if (bt.active) {
    btStatus.textContent = T(
      `蓝牙服务运行中（RFCOMM 通道 ${bt.channel}）。在手机端切到「蓝牙模式」并选择本机即可直连，无需扫码。`,
      `Bluetooth service running (RFCOMM channel ${bt.channel}). Switch to Bluetooth mode on your phone and select this PC — no QR scan needed.`
    );
    btStatus.className = "help";
  } else {
    btStatus.textContent = T(
      "未启用。适合没有 Wi-Fi 或公司内网隔离的场景：先在 Windows 蓝牙设置里与手机配对，开启并保存后在手机端切到「蓝牙模式」即可直连。",
      "Disabled. Ideal without Wi-Fi or on isolated corporate networks: pair your phone in Windows Bluetooth settings first, enable & save, then select Bluetooth mode on your phone."
    );
    btStatus.className = "help";
  }

  $("lanEnabled").checked = !!cfg.lan_enabled;
  $("lanPort").value = cfg.lan_port;
  paintLan(cfg);
  const pairing = state.pairing;
  const qrBox = $("qrBox");
  if (pairing.enabled && pairing.qr) {
    qrBox.classList.remove("empty");
    qrBox.innerHTML = pairing.qr;
  } else {
    qrBox.classList.add("empty");
    qrBox.textContent = cfg.lan_enabled
      ? T("配对服务未启动", "Pairing service stopped")
      : T("未启用", "Disabled");
  }
  $("pairUrl").textContent = pairing.url || "—";
  const lanError = $("lanError");
  if (pairing.error) {
    lanError.textContent = T("启动失败：", "Failed to start: ") + pairing.error;
    lanError.className = "help error";
  } else {
    lanError.textContent = T(
      "端口被占用时会自动顺延；修改端口或开关后点保存生效。",
      "Automatically increments if the port is busy; save after changing port or toggle."
    );
    lanError.className = "help";
  }
  $("lanHost").textContent = pairing.host
    ? T(
        `电脑局域网地址：${pairing.host}:${pairing.port}（也可通过 mDNS 自动发现）`,
        `PC address: ${pairing.host}:${pairing.port} (also discoverable via mDNS)`
      )
    : T(
        "没有找到局域网地址，手机可能只能靠扫码里的 IP 连接。",
        "No LAN address detected; your phone may only connect via the IP inside the QR code."
      );

  paintHardware();

  const net = cfg.network || {};
  $("netProxyEnabled").checked = !!net.proxy_enabled;
  $("netProxyUrl").value = net.proxy_url || "";
  paintProxyType(net.proxy_type || "http");

  paintOverlayAppearance(cfg);

  const histEnabled = cfg.history_enabled !== false;
  $("historyEnabled").checked = histEnabled;
  syncHistoryEnabledUi(histEnabled);
  $("historyLimit").value = cfg.history_limit;
  const retention = cfg.history_retention_days ?? 30;
  $("historyRetention").value = [0, 7, 30].includes(retention) ? String(retention) : "30";
  paintHistory();

  $("verText").textContent = "TapSay " + rt.version;
  themeMode = cfg.theme === "light" ? "light" : "dark";
  renderThemeButton();
  applyTheme(rt.theme);
  $("adminText").textContent = rt.admin
    ? T("管理员", "Administrator")
    : T("普通权限（如需往管理员窗口打字可按需提权）", "Standard user (elevate on demand for admin windows)");
  const btnAdmin = $("btnRestartAdmin");
  if (btnAdmin) btnAdmin.hidden = !!rt.admin;
  $("dataDir").textContent = rt.data_dir;
  $("autostartToggle").checked = !!rt.autostart;
  $("runAsAdminToggle").checked = !!cfg.run_as_admin;
  $("rdpCompatToggle").checked = !!cfg.rdp_hotkey_compat;

  const adminState = $("adminState");
  adminState.className = "state" + (rt.admin ? "" : " warn");
  adminState.disabled = !!rt.admin;
  adminState.title = rt.admin
    ? T("当前以管理员权限运行", "Running as Administrator")
    : T("点击前往「常规设置」提升为管理员权限", "Click to elevate in General settings");
  adminState.querySelector("span").textContent = rt.admin
    ? T("管理员模式", "Administrator")
    : T("普通权限 · 去提权 ›", "Standard · Elevate ›");
}

function escapeHtml(text) {
  return String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
}
function escapeAttr(text) {
  return escapeHtml(text);
}

function ensureHwConfig() {
  if (!state.config.hardware) {
    state.config.hardware = {
      enabled: true,
      invert_knob: false,
      led_enabled: true,
      swap_rgb_rg: true,
      led_brightness: 35,
      key1: { kind: "retype_last", param: "" },
      key2: { kind: "ai_speak", param: "" },
      key3: { kind: "speak", param: "" },
      knob_press: { kind: "key", param: "Enter" },
      knob_cw: { kind: "volume_up", param: "" },
      knob_ccw: { kind: "volume_down", param: "" },
    };
  }
  return state.config.hardware;
}

const HW_SLOTS = [
  { key: "knob_press", group: "knob", zh: "旋钮向下按压", en: "Knob Press", subZh: "GP8 · 旋钮开关", subEn: "GP8 · Encoder SW", allowHold: true },
  { key: "knob_cw", group: "knob", zh: "旋钮顺时针旋转", en: "Knob Clockwise", subZh: "每转一格触发", subEn: "Per detent step", allowHold: false },
  { key: "knob_ccw", group: "knob", zh: "旋钮逆时针旋转", en: "Knob Counter-CW", subZh: "每转一格触发", subEn: "Per detent step", allowHold: false },
  { key: "key1", group: "keys", zh: "圆形键 · 按键 1", en: "Circle Key · Key 1", subZh: "GP2 · 顶部", subEn: "GP2 · Top", allowHold: true },
  { key: "key2", group: "keys", zh: "AI 键 · 按键 2", en: "AI Key · Key 2", subZh: "GP3 · 中间", subEn: "GP3 · Middle", allowHold: true },
  { key: "key3", group: "keys", zh: "声波键 · 按键 3", en: "Wave Key · Key 3", subZh: "GP4 · 底端", subEn: "GP4 · Bottom", allowHold: true },
];

const HW_ACTIONS = [
  { id: "speak", zh: "语音输入", en: "Voice Input", holdOnly: true },
  { id: "ai_speak", zh: "语音输入 + AI 整理", en: "Voice Input + AI Polish", holdOnly: true },
  { id: "toggle_ai", zh: "开关 AI 整理", en: "Toggle AI Polish" },
  { id: "cycle_ai_next", zh: "切换下一个 AI 风格", en: "Next AI Style" },
  { id: "cycle_ai_prev", zh: "切换上一个 AI 风格", en: "Previous AI Style" },
  { id: "retype_last", zh: "重新上屏最近一条", en: "Re-insert Last Transcript" },
  { id: "volume_up", zh: "系统音量 +", en: "Volume Up" },
  { id: "volume_down", zh: "系统音量 -", en: "Volume Down" },
  { id: "volume_mute", zh: "系统静音 / 取消静音", en: "Mute / Unmute" },
  { id: "media_play_pause", zh: "媒体 播放 / 暂停", en: "Media Play / Pause" },
  { id: "media_next", zh: "媒体 下一曲", en: "Media Next Track" },
  { id: "media_prev", zh: "媒体 上一曲", en: "Media Previous Track" },
  { id: "scroll_up", zh: "页面向上滚动", en: "Scroll Up" },
  { id: "scroll_down", zh: "页面向下滚动", en: "Scroll Down" },
  { id: "key", zh: "发送按键 / 组合快捷键", en: "Send Key / Shortcut", param: "key" },
  { id: "launch_app", zh: "启动软件 / 打开网址", en: "Launch App / Open URL", param: "app" },
  { id: "none", zh: "无动作", en: "Disabled" },
];

function paintHardwareStatus(hwRt) {
  const badge = $("hwConnBadge");
  const text = $("hwConnText");
  const meta = $("hwDevMeta");
  if (!badge) return;
  const connected = !!(hwRt && hwRt.connected);
  badge.classList.toggle("on", connected);
  if (connected) {
    text.textContent = T("已连接", "Connected");
    const vid = Number(hwRt.vid || 0).toString(16).toUpperCase().padStart(4, "0");
    const pid = Number(hwRt.pid || 0).toString(16).toUpperCase().padStart(4, "0");
    meta.textContent = `VID ${vid} · PID ${pid} · USB Vendor HID`;
  } else {
    text.textContent = T("未检测到控制器", "Controller Not Detected");
    meta.textContent = T("插上 USB-C 线后自动连接", "Connects automatically via USB-C");
  }
}

function hwActionShortLabel(act) {
  if (!act || !act.kind || act.kind === "none") return T("未绑定", "Unassigned");
  switch (act.kind) {
    case "speak":
      return T("语音输入", "Voice Input");
    case "ai_speak":
      return T("语音输入 + AI 整理", "Voice Input + AI Polish");
    case "toggle_ai":
      return T("开关 AI 整理", "Toggle AI");
    case "cycle_ai_next":
      return T("下个 AI 风格", "Next AI Style");
    case "cycle_ai_prev":
      return T("上个 AI 风格", "Prev AI Style");
    case "retype_last":
      return T("重新上屏", "Re-insert Last");
    case "volume_up":
      return T("音量 +", "Vol +");
    case "volume_down":
      return T("音量 -", "Vol -");
    case "volume_mute":
      return T("静音切换", "Mute");
    case "media_play_pause":
      return T("播放 / 暂停", "Play / Pause");
    case "media_next":
      return T("下一曲", "Next Track");
    case "media_prev":
      return T("上一曲", "Prev Track");
    case "scroll_up":
      return T("向上滚动", "Scroll Up");
    case "scroll_down":
      return T("向下滚动", "Scroll Down");
    case "key":
      return (act.param || "").trim() || T("快捷键", "Shortcut");
    case "launch_app": {
      const raw = (act.param || "").trim();
      if (!raw) return T("启动软件", "Launch App");
      if (/^https?:\/\//i.test(raw)) return raw.replace(/^https?:\/\//i, "").split("/")[0];
      const base = raw.split(/[\\/]/).pop() || raw;
      return base.replace(/\.exe$/i, "");
    }
    default:
      return T("未绑定", "Unassigned");
  }
}

function hwKnobSpinSummary(cw, ccw) {
  const a = cw?.kind || "none";
  const b = ccw?.kind || "none";
  if ((a === "volume_up" && b === "volume_down") || (a === "volume_down" && b === "volume_up")) {
    return T("系统音量 ±", "System Volume ±");
  }
  if ((a === "scroll_up" && b === "scroll_down") || (a === "scroll_down" && b === "scroll_up")) {
    return T("页面滚动 ↑↓", "Page Scroll ↑↓");
  }
  if ((a === "cycle_ai_next" && b === "cycle_ai_prev") || (a === "cycle_ai_prev" && b === "cycle_ai_next")) {
    return T("切换 AI 风格", "Cycle AI Style");
  }
  if ((a === "media_next" && b === "media_prev") || (a === "media_prev" && b === "media_next")) {
    return T("切歌 ⏮⏭", "Prev / Next Track");
  }
  if (a === "none" && b === "none") return T("未绑定", "Unassigned");
  return `${hwActionShortLabel(cw)} / ${hwActionShortLabel(ccw)}`;
}

function paintHardwareCallouts(hw) {
  const setText = (id, text) => {
    const el = $(id);
    if (el) el.textContent = text;
  };
  setText("hwCallKnobSpinVal", hwKnobSpinSummary(hw.knob_cw, hw.knob_ccw));
  setText("hwCallKnobPressVal", hwActionShortLabel(hw.knob_press));
  setText("hwCallK1Val", hwActionShortLabel(hw.key1));
  setText("hwCallK2Val", hwActionShortLabel(hw.key2));
  setText("hwCallK3Val", hwActionShortLabel(hw.key3));
}

function paintHardwareTriggerMode(mode) {
  const m = mode === "toggle" || mode === "hybrid" ? mode : "hold";
  document.querySelectorAll("#hwTriggerModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.hwTriggerMode === m);
  });
  const hint = $("hwTriggerModeHint");
  if (hint) {
    if (m === "toggle") {
      hint.textContent = T(
        "硬件「语音输入 / AI 整理」实体键采用「仅点击开关」：按一下开始录音，再按一下结束上屏，与键盘触发模式相互独立。",
        "Hardware voice/AI buttons use Click to Toggle: press once to start, press again to stop — independent of keyboard mode."
      );
    } else if (m === "hybrid") {
      hint.textContent = T(
        "硬件「语音输入 / AI 整理」实体键采用「混合模式」：长按说话松开上屏，轻点锁定再按结束，与键盘触发模式相互独立。",
        "Hardware voice/AI buttons use Hybrid mode: hold to talk, quick tap to lock — independent of keyboard mode."
      );
    } else {
      hint.textContent = T(
        "硬件「语音输入 / AI 整理」实体键采用「仅按住说话」：按住说话、松开立刻上屏（短于 250 ms 误碰自动忽略），与键盘触发模式相互独立。",
        "Hardware voice/AI buttons use Hold to Talk: hold to speak and release to insert (<250 ms bumps ignored) — independent of keyboard mode."
      );
    }
  }
}

function paintHardware() {
  const hw = ensureHwConfig();
  paintHardwareStatus(state.hardware || {});
  paintHardwareCallouts(hw);
  paintHardwareTriggerMode(hw.trigger_mode || "hold");
  $("hwEnabled").checked = !!hw.enabled;
  $("hwInvertKnob").checked = !!hw.invert_knob;
  $("hwLedEnabled").checked = !!hw.led_enabled;
  $("hwSwapRg").checked = !!hw.swap_rgb_rg;
  const br = Number(hw.led_brightness ?? 35);
  $("hwLedBrightness").value = String(br);
  $("hwLedBrightnessVal").textContent = br + "%";

  const list = $("hwMapList");
  let lastGroup = "";
  list.innerHTML = HW_SLOTS.map((slot) => {
    const act = hw[slot.key] || { kind: "none", param: "" };
    const opts = HW_ACTIONS.filter((a) => slot.allowHold || !a.holdOnly)
      .map(
        (a) =>
          `<option value="${a.id}"${a.id === act.kind ? " selected" : ""}>${escapeHtml(T(a.zh, a.en))}</option>`
      )
      .join("");
    let paramHtml = "";
    if (act.kind === "key") {
      paramHtml = `
        <input type="text" data-hw-param="${slot.key}" value="${escapeAttr(act.param || "")}" spellcheck="false" placeholder="${escapeAttr(T("如 Enter / Win+D / Ctrl+Shift+V", "e.g. Enter / Win+D / Ctrl+Shift+V"))}" />
        <button type="button" class="ghost sm" data-hw-rec="${slot.key}">${T("录入", "Record")}</button>
      `;
    } else if (act.kind === "launch_app") {
      paramHtml = `
        <input type="text" data-hw-param="${slot.key}" value="${escapeAttr(act.param || "")}" spellcheck="false" placeholder="${escapeAttr(T("软件路径或 https:// 网址", "Executable path or https:// URL"))}" />
        <button type="button" class="ghost sm" data-hw-browse="${slot.key}">${T("浏览…", "Browse…")}</button>
      `;
    }
    let groupHdr = "";
    if (slot.group !== lastGroup) {
      lastGroup = slot.group;
      const gTitle =
        slot.group === "knob"
          ? T("旋钮（顶部）", "Rotary Knob (Top)")
          : T("三颗机械按键（从上到下）", "Mechanical Keys (Top to Bottom)");
      groupHdr = `<div class="hw-map-group-title">${escapeHtml(gTitle)}</div>`;
    }
    return `${groupHdr}
      <div class="hw-map-row" data-hw-row="${slot.key}">
        <div class="hw-map-label">
          <span>${escapeHtml(T(slot.zh, slot.en))}</span>
          <small>${escapeHtml(T(slot.subZh, slot.subEn))}</small>
        </div>
        <select data-hw-kind="${slot.key}">${opts}</select>
        <div class="hw-map-param">${paramHtml}</div>
      </div>
    `;
  }).join("");
}

function paintHotwords() {
  const words = state.config.hotwords || [];
  const box = $("hotwords");
  if (!words.length) {
    box.innerHTML = `<span class="help">${escapeHtml(T("还没有热词", "No hotwords yet"))}</span>`;
    return;
  }
  box.innerHTML = words
    .map(
      (word, index) =>
        `<span class="chip">${escapeHtml(word)}<b data-index="${index}" title="${escapeAttr(T("删除", "Remove"))}">×</b></span>`
    )
    .join("");
}

const expandedHistory = new Set();

function syncHistoryEnabledUi(enabled) {
  const hint = $("historyDisabledHint");
  const row = $("historyRetentionRow");
  if (hint) hint.hidden = !!enabled;
  if (row) row.classList.toggle("is-disabled", !enabled);
  if ($("historyLimit")) $("historyLimit").disabled = !enabled;
  if ($("historyRetention")) $("historyRetention").disabled = !enabled;
}

function paintHistory() {
  const items = state.history || [];
  const countEl = $("historyCount");
  if (countEl) {
    countEl.textContent = T(
      `共 ${items.length} 条`,
      items.length === 1 ? "1 item" : `${items.length} items`
    );
  }
  const box = $("historyList");
  if (!items.length) {
    expandedHistory.clear();
    const disabled = state.config && state.config.history_enabled === false;
    box.innerHTML = `<div class="empty-state">${escapeHtml(
      disabled
        ? T("历史记录已关闭，新的识别不会保存在这里", "History recording is turned off")
        : T("还没有识别记录", "No transcripts yet")
    )}</div>`;
    return;
  }
  const allPresets = allAiPresets();
  const defaultPreset = (state.config && state.config.ai && state.config.ai.preset) || "daily";
  box.innerHTML = items
    .map((item, index) => {
      const itemId = item.id || String(index);
      const hasRaw = typeof item.raw_text === "string" && item.raw_text.length > 0;
      const presetLabel = presetLabelOf(item.ai_preset);
      const badge =
        item.source === "phone"
          ? `<span class="badge phone">${T("手机", "Phone")}</span>`
          : item.source === "pc-ai" || hasRaw
            ? `<span class="badge ai">${presetLabel ? `${T("AI 整理", "AI Polish")} · ${escapeHtml(presetLabel)}` : T("AI 整理", "AI Polish")}</span>`
            : `<span class="badge">${T("电脑", "PC")}</span>`;
      const seconds = ((item.ms || 0) / 1000).toFixed(1);
      const isOpen = expandedHistory.has(itemId);
      const toggleText = isOpen
        ? T("收起", "Hide")
        : hasRaw
          ? T("展开原文", "Show Raw")
          : T("AI 整理", "AI Polish");
      const curPreset = allPresets.some((p) => p.id === item.ai_preset) ? item.ai_preset : defaultPreset;
      const presetOptions = allPresets
        .map(
          (p) =>
            `<option value="${escapeAttr(p.id)}"${p.id === curPreset ? " selected" : ""}>${escapeHtml(p.label)}</option>`
        )
        .join("");

      const detailHtml = isOpen
        ? `<div class="hitem-detail">
            ${
              hasRaw
                ? `<div class="hitem-raw">
                    <div class="hitem-raw-body">
                      <span class="hitem-raw-label">${T("原始文本", "Original text")}</span>
                      <div class="hitem-raw-text">${escapeHtml(item.raw_text)}</div>
                    </div>
                    <button class="ghost sm" data-retype-raw="${escapeAttr(itemId)}">${T("上屏原文", "Insert Raw")}</button>
                  </div>`
                : ""
            }
            <div class="hitem-repolish">
              <label>${T("整理风格", "Style")}</label>
              <select class="hitem-preset" data-preset-for="${escapeAttr(itemId)}">${presetOptions}</select>
              <button class="ghost sm" data-repolish="${escapeAttr(itemId)}">${hasRaw ? T("重新整理", "Re-Polish") : T("开始整理", "Polish")}</button>
            </div>
          </div>`
        : "";

      return `<div class="hitem${isOpen ? " open" : ""}">
        <div class="hitem-main">
          <div class="body">
            <div class="meta">${badge}<span>${escapeHtml(item.at)}</span><span>${seconds}s</span></div>
            <div class="text">${escapeHtml(item.text)}</div>
          </div>
          <div class="hitem-actions">
            <button class="ghost sm" data-toggle-raw="${escapeAttr(itemId)}">${toggleText}</button>
            <button class="ghost sm" data-retype="${escapeAttr(itemId)}">${T("重新上屏", "Insert")}</button>
            <button class="ghost sm hitem-del" data-delete-history="${escapeAttr(itemId)}" title="${escapeAttr(T("删除这条记录", "Delete this item"))}" aria-label="${escapeAttr(T("删除这条记录", "Delete this item"))}">×</button>
          </div>
        </div>
        ${detailHtml}
      </div>`;
    })
    .join("");
}

// ------------------------------------------------------------------ events

let overlayPreviewMode = "multiline";
let overlayPreviewRunning = false;

function paintOverlayAppearance(cfg) {
  const validLayouts = ["left", "right", "bottom", "top", "header"];
  const layout = validLayouts.includes(cfg && cfg.overlay_layout) ? cfg.overlay_layout : "left";
  const allowsVertical = layout === "left" || layout === "right";
  const validViz = [
    "wave",
    "meter_rgb",
    "meter_mono",
    "meter_center",
    "meter_vertical",
    "meter_vertical_mono",
  ];
  const isVerticalViz = (v) => v === "meter_vertical" || v === "meter_vertical_mono";
  let viz = validViz.includes(cfg && cfg.overlay_visualizer) ? cfg.overlay_visualizer : "wave";
  if (isVerticalViz(viz) && !allowsVertical) {
    viz = "wave";
    if (cfg) cfg.overlay_visualizer = "wave";
  }

  document.querySelectorAll("#overlayLayoutChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.overlayLayout === layout);
  });
  document.querySelectorAll("#overlayVizChips button").forEach((btn) => {
    const isVert = isVerticalViz(btn.dataset.overlayViz);
    btn.disabled = isVert && !allowsVertical;
    btn.title =
      isVert && !allowsVertical
        ? T("仅在「左侧居中」或「右侧居中」排版下可用", "Only available with Left Centered or Right Centered layout")
        : "";
    btn.classList.toggle("on", btn.dataset.overlayViz === viz);
  });
  document.querySelectorAll("#overlayPreviewModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.previewMode === overlayPreviewMode);
  });

  const layoutHint = $("overlayLayoutHint");
  if (layoutHint) {
    if (layout === "top") {
      layoutHint.textContent = T(
        "单行保持紧凑灵动岛胶囊；超出单行自动换行并向上平滑增高，宽幅动效条居中显示在顶部，下方文字左右对称通栏铺满（最多 5 行，超出向上滚出并顶部淡出）。",
        "Compact single-line pill expanding into a card with the wide visualizer centered on top and full-width wrapped text below (up to 5 lines with top fade)."
      );
    } else if (layout === "header") {
      layoutHint.textContent = T(
        "单行保持紧凑灵动岛胶囊；超出单行切换为卡片形态，顶部左侧显示音量动效与当前状态（如「录音中」「AI 整理」），下方文字左右对称通栏排布（最多 5 行，超出向上滚出并顶部淡出）。",
        "Compact single-line pill that expands into a card on long sentences: compact status header (visualizer + status label) on top with full-width wrapped text below (up to 5 lines with top fade)."
      );
    } else if (layout === "left") {
      layoutHint.textContent = T(
        "动效条始终在左侧垂直居中，文字在右侧自动换行（最多 5 行）；此排版支持切换「竖向电平条」，随气泡高度自适应拉长撑满左侧。",
        "Visualizer stays vertically centered on the left with wrapped text on the right (up to 5 lines); unlocks the Vertical LED Meter that scales with card height."
      );
    } else if (layout === "right") {
      layoutHint.textContent = T(
        "文字在左侧自然排布，动效条在右侧垂直居中（单行与多行均在右侧）；此排版支持切换「竖向电平条」，随气泡高度自适应拉长撑满右侧。",
        "Text aligns on the left while the visualizer stays vertically centered on the right (both single- and multi-line); unlocks the Vertical LED Meter."
      );
    } else {
      layoutHint.textContent = T(
        "单行保持紧凑灵动岛胶囊；超出单行自动换行并向上平滑增高（最宽 560 px、最多 5 行，超出后向上滚出并顶部淡出），文字左右对称铺满，动效条稳坐底部正中。",
        "Compact single-line pill that smoothly grows upward up to 5 lines (560 px wide with top fade on overflow), keeping full-width symmetric text above and the visualizer centered at the bottom."
      );
    }
  }

  const vizHint = $("overlayVizHint");
  if (vizHint) {
    if (viz === "meter_rgb") {
      vizHint.textContent = T(
        "录音棚分段 LED 电平条：完整复刻「测试麦克风」的绿 → 黄 → 红逐格点亮效果与峰值保持格（AI 模式仍保留紫色 ✦ 星标与边框区分）。",
        "Studio segmented LED meter (green → yellow → red) with peak-hold indicator matching the Mic Test meter (AI mode keeps the purple ✦ badge and outline)."
      );
    } else if (viz === "meter_mono") {
      vizHint.textContent = T(
        "极简单色分段电平条：跟随当前状态色（普通浅白/青、AI 亮紫）逐格点亮并附带峰值保持格，风格最素雅克制。",
        "Minimal monochrome segmented LED meter following the active state color (clean white/teal, purple in AI mode) with peak hold."
      );
    } else if (viz === "meter_center") {
      vizHint.textContent = T(
        "中心对称分段电平条：从正中央向左右两侧对称扩散点亮（绿 → 黄 → 红 + 双侧峰值保持），搭配「底部居中 / 顶部居中」排版视觉最对称。",
        "Center-outward symmetric segmented LED meter (green → yellow → red with dual peak hold), balanced symmetrically with Bottom/Top Centered layouts."
      );
    } else if (viz === "meter_vertical") {
      vizHint.textContent = T(
        "竖向三色电平条（仅左/右侧居中可用）：从下往上按录音棚绿 → 黄 → 红逐格点亮并附峰值保持格，随多行气泡高度自适应拉长撑满侧边。",
        "Vertical RGB LED meter (Left/Right Centered only): lights bottom-to-top (green → yellow → red with peak hold) and stretches dynamically to match card height."
      );
    } else if (viz === "meter_vertical_mono") {
      vizHint.textContent = T(
        "竖向单色电平条（仅左/右侧居中可用）：从下往上按当前状态色（普通浅白/青、AI 亮紫）逐格点亮并附峰值保持格，随多行气泡高度自适应拉长。",
        "Vertical monochrome LED meter (Left/Right Centered only): lights bottom-to-top in the active state color (white/teal, purple in AI mode) with peak hold and adaptive height."
      );
    } else {
      vizHint.textContent = T(
        "经典对数 dBFS 错峰律动声波：单行 5 根，底部/顶部居中多行卡片下自动舒展为 9 根对称声波。",
        "Logarithmic dBFS animated sound wave: 5 bars on single-line capsules and 9 symmetric bars on Bottom/Top Centered multi-line cards."
      );
    }
  }
}

function stopOverlayPreview() {
  if (!overlayPreviewRunning) return;
  overlayPreviewRunning = false;
  invoke("preview_overlay", { mode: "stop" }).catch(() => {});
}

function syncOverlayPreview() {
  const shouldShow =
    activeTab === "appearance" &&
    !document.hidden &&
    document.hasFocus() &&
    state &&
    state.config;
  if (shouldShow) {
    overlayPreviewRunning = true;
    invoke("preview_overlay", {
      mode: overlayPreviewMode,
      layout: state.config.overlay_layout || "left",
      visualizer: state.config.overlay_visualizer || "wave",
    }).catch((e) => toast(String(e), "err"));
  } else {
    stopOverlayPreview();
  }
}

function selectTab(tab) {
  if (!TITLE_ZH[tab]) return;
  activeTab = tab;
  if (tab !== "recording" && micTesting) {
    stopMicTest();
  }
  document.querySelectorAll("nav button").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === tab);
  });
  document.querySelectorAll(".pane").forEach((pane) => {
    pane.classList.toggle("active", pane.id === "pane-" + tab);
  });
  const [title, hint] = titleOf(tab);
  $("paneTitle").textContent = title;
  $("paneHint").textContent = hint;
  syncOverlayPreview();
}

document.querySelectorAll("nav button").forEach((button) => {
  button.addEventListener("click", () => selectTab(button.dataset.tab));
});

function onInput(id, apply) {
  $(id).addEventListener("input", () => {
    apply($(id).value);
    markDirty();
  });
}
function onToggle(id, apply) {
  $(id).addEventListener("change", () => {
    apply($(id).checked);
    markDirty();
  });
}

onInput("doubaoKey", (v) => (state.config.asr.doubao.api_key = v.trim()));
onInput("doubaoResource", (v) => (state.config.asr.doubao.resource_id = v.trim()));
onInput("doubaoEndpoint", (v) => {
  state.config.asr.doubao.endpoint = v.trim();
  paintDoubaoMode(v.trim());
});
onToggle("doubaoEnableNonstream", (v) => (state.config.asr.doubao.enable_nonstream = v));
onToggle("doubaoEnableDdc", (v) => (state.config.asr.doubao.enable_ddc = v));
document.querySelectorAll("#doubaoModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const ep = btn.dataset.doubaoEndpoint;
    state.config.asr.doubao.endpoint = ep;
    $("doubaoEndpoint").value = ep;
    paintDoubaoMode(ep);
    const testOut = $("asrTestResult");
    if (testOut) {
      testOut.hidden = true;
      testOut.textContent = "";
    }
    markDirty();
  });
});
onInput("qwenKey", (v) => (state.config.asr.qwen.api_key = v.trim()));
onInput("qwenWorkspace", (v) => (state.config.asr.qwen.workspace = v.trim()));
onInput("qwenRegion", (v) => (state.config.asr.qwen.region = v.trim()));
onInput("qwenModel", (v) => {
  state.config.asr.qwen.model = v.trim();
  paintQwenMode(v.trim());
});
document.querySelectorAll("#qwenModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const model = btn.dataset.qwenModel;
    state.config.asr.qwen.model = model;
    $("qwenModel").value = model;
    paintQwenMode(model);
    const testOut = $("asrTestResult");
    if (testOut) {
      testOut.hidden = true;
      testOut.textContent = "";
    }
    markDirty();
  });
});
onInput("qwenLanguage", (v) => (state.config.asr.qwen.language = v.trim()));
onInput("qwenVad", (v) => (state.config.asr.qwen.vad_model = v.trim()));
onInput("qwenSilence", (v) => (state.config.asr.qwen.max_sentence_silence = Number(v) || 800));
onToggle("qwenKeepDialect", (v) => (state.config.asr.qwen.keep_dialect = v));
onToggle("qwenDisfluencyRemoval", (v) => (state.config.asr.qwen.disfluency_removal = v));
onToggle("qwenIntermediateResult", (v) => (state.config.asr.qwen.intermediate_result = v));
onInput("geminiKey", (v) => (state.config.asr.gemini.api_key = v.trim()));
onInput("geminiModel", (v) => {
  state.config.asr.gemini.model = v.trim();
  paintGeminiMode(state.config.asr.gemini.mode, v.trim());
});
onInput("geminiLanguage", (v) => (state.config.asr.gemini.language = v.trim()));
onInput("geminiEndpoint", (v) => (state.config.asr.gemini.endpoint = v.trim()));
document.querySelectorAll("#geminiModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const mode = btn.dataset.geminiMode;
    state.config.asr.gemini.mode = mode;
    paintGeminiMode(mode, state.config.asr.gemini.model);
    const testOut = $("asrTestResult");
    if (testOut) {
      testOut.hidden = true;
      testOut.textContent = "";
    }
    markDirty();
  });
});

onInput("deepgramKey", (v) => (state.config.asr.deepgram.api_key = v.trim()));
onInput("deepgramModel", (v) => {
  state.config.asr.deepgram.model = v.trim();
  paintDeepgramMode(v.trim());
});
onInput("deepgramLanguage", (v) => (state.config.asr.deepgram.language = v.trim()));
onToggle("deepgramSmartFormat", (v) => (state.config.asr.deepgram.smart_format = v));
onInput("deepgramEndpoint", (v) => (state.config.asr.deepgram.endpoint = v.trim()));
document.querySelectorAll("#deepgramModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const model = btn.dataset.deepgramModel;
    state.config.asr.deepgram.model = model;
    $("deepgramModel").value = model;
    paintDeepgramMode(model);
    const testOut = $("asrTestResult");
    if (testOut) {
      testOut.hidden = true;
      testOut.textContent = "";
    }
    markDirty();
  });
});

onInput("openaiBase", (v) => {
  state.config.asr.openai.base_url = v.trim();
  paintOpenAiPreset(v.trim());
});
onInput("openaiKey", (v) => (state.config.asr.openai.api_key = v.trim()));
onInput("openaiModel", (v) => (state.config.asr.openai.model = v.trim()));
onInput("openaiLanguage", (v) => (state.config.asr.openai.language = v.trim()));
document.querySelectorAll("#openaiPresetChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const base = btn.dataset.openaiBase;
    const model = btn.dataset.openaiModel;
    state.config.asr.openai.base_url = base;
    state.config.asr.openai.model = model;
    $("openaiBase").value = base;
    $("openaiModel").value = model;
    paintOpenAiPreset(base);
    const testOut = $("asrTestResult");
    if (testOut) {
      testOut.hidden = true;
      testOut.textContent = "";
    }
    markDirty();
  });
});

document.querySelectorAll("#providerChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.config.asr.provider = btn.dataset.provider;
    paintAsr(state.config.asr);
    markDirty();
  });
});

document.querySelectorAll("[data-url]").forEach((btn) => {
  btn.addEventListener("click", () => {
    if (!btn.dataset.url) return;
    invoke("open_url", { url: btn.dataset.url }).catch((error) => toast(String(error), "err"));
  });
});

// Show / hide the API key fields. Only the input's type changes; the value is untouched.
document.querySelectorAll(".secret .reveal").forEach((btn) => {
  btn.addEventListener("click", () => {
    const input = $(btn.dataset.target);
    if (!input) return;
    const show = input.type === "password";
    input.type = show ? "text" : "password";
    btn.classList.toggle("on", show);
    btn.title = show ? T("隐藏明文", "Hide secret") : T("显示明文", "Show secret");
    btn.setAttribute("aria-label", btn.title);
  });
});

function paintPrimaryHotkeyState(enabled) {
  const on = enabled !== false;
  const wrap = $("primaryHotkeyWrap");
  if (wrap) wrap.hidden = !on;
  const hint = $("peripheralOnlyHint");
  if (hint) hint.hidden = on;
  const keyName = KN((state && state.runtime && state.runtime.hotkey_name) || "右 Alt");
  $("hotkeyState").textContent = on
    ? T("触发键 ", "Hotkey: ") + keyName
    : T("仅外设触发", "Peripherals Only");
  if (state && state.config && state.config.ai) {
    paintAiTriggerMode(state.config.ai);
  }
}

onToggle("hotkeyEnabled", (v) => {
  state.config.hotkey_enabled = v;
  paintPrimaryHotkeyState(v);
});

function paintTriggerMode(mode) {
  const m = mode === "toggle" || mode === "hybrid" ? mode : "hold";
  document.querySelectorAll("#triggerModeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.triggerMode === m);
  });
  const wrap = $("tapThresholdWrap");
  if (wrap) wrap.hidden = m !== "hybrid";
  const hint = $("triggerModeHint");
  if (hint) {
    if (m === "toggle") {
      hint.textContent = T(
        "按一下开始录音（松手继续录），再按一下结束并上屏。录音中按 Esc 取消。",
        "Press once to start recording (release freely), press again to stop and insert. Esc cancels."
      );
    } else if (m === "hybrid") {
      hint.textContent = T(
        "按住说话，松开上屏；轻点一下锁定录音，再按一次结束。录音中按 Esc 取消。",
        "Hold to speak and release to insert; quick tap locks recording until pressed again. Esc cancels."
      );
    } else {
      hint.textContent = T(
        "按住开始说话，松开立刻上屏，不会误触锁定（短于 250 ms 的误碰会自动静默忽略）。录音中按 Esc 取消。",
        "Hold to speak and release to insert, never locking by mistake (accidental taps under 250 ms are silently ignored). Esc cancels."
      );
    }
  }
}

document.querySelectorAll("#triggerModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const mode = btn.dataset.triggerMode;
    state.config.trigger_mode = mode;
    paintTriggerMode(mode);
    markDirty();
  });
});

onInput("tapThreshold", (v) => {
  state.config.tap_threshold_ms = Number(v);
  $("tapValue").textContent = v + " ms";
});
onToggle("removePeriod", (v) => {
  state.config.remove_trailing_period = v;
  schedulePreview();
});
onToggle("punctToSpace", (v) => {
  state.config.punctuation_to_space = v;
  syncPeriodToggle();
  schedulePreview();
});
onToggle("richeditDirectInsert", (v) => {
  state.config.richedit_direct_insert = v;
});
onInput("clipboardRestoreDelay", (v) => {
  const ms = Number(v);
  state.config.clipboard_restore_delay_ms = ms;
  paintClipboardRestoreValue(ms);
});

function paintClipboardRestoreValue(ms) {
  $("clipboardRestoreValue").textContent = ms <= 0 ? T("不恢复", "Off") : ms + " ms";
}

function paintOutputMode(mode) {
  const active = mode === "sendinput" ? "sendinput" : "clipboard";
  const slider = $("outputModeSlider");
  if (slider) {
    slider.dataset.active = active;
    slider.querySelectorAll("button").forEach((btn) => {
      const on = btn.dataset.mode === active;
      btn.classList.toggle("on", on);
      btn.setAttribute("aria-checked", on ? "true" : "false");
    });
  }
  const isClip = active === "clipboard";
  $("clipboardOptions").hidden = !isClip;
  $("sendinputOptions").hidden = isClip;
}

document.querySelectorAll("#outputModeSlider button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const mode = btn.dataset.mode === "sendinput" ? "sendinput" : "clipboard";
    if (state.config.output_mode !== mode) {
      state.config.output_mode = mode;
      paintOutputMode(mode);
      markDirty();
    }
  });
});

// Turning sentence punctuation into spaces already removes a trailing full stop, so the
// older switch has nothing left to do while the new one is on.
function syncPeriodToggle() {
  const replaced = $("punctToSpace").checked;
  $("removePeriod").disabled = replaced;
  $("removePeriodRow").classList.toggle("disabled", replaced);
}

// The preview calls the same Rust post-processing the dictation path uses, so the rules
// live in exactly one place.
let previewTimer = null;

function schedulePreview() {
  if (previewTimer) clearTimeout(previewTimer);
  previewTimer = setTimeout(refreshPreview, 120);
}

async function refreshPreview() {
  const out = $("previewOut");
  const raw = $("previewIn") ? $("previewIn").value : "";
  if (!raw) {
    out.classList.add("empty");
    out.textContent = T("输入一句话，这里显示最终会打出的文字", "Processed output will appear here");
    return;
  }
  try {
    const result = await invoke("preview_postprocess", {
      text: raw,
      punctuationToSpace: $("punctToSpace").checked,
      removeTrailingPeriod: $("removePeriod").checked,
    });
    out.classList.remove("empty");
    out.textContent = result === "" ? T("（空字符串）", "(empty)") : result;
  } catch (error) {
    out.classList.add("empty");
    out.textContent = T("预览失败：", "Preview failed: ") + error;
  }
}

$("previewIn").addEventListener("input", schedulePreview);
$("btnSample").addEventListener("click", () => {
  $("previewIn").value = previewSample();
  refreshPreview();
});

document.querySelectorAll("#langChips button").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const lang = btn.dataset.lang;
    try {
      state = await invoke("set_language", { language: lang });
      paint();
    } catch (error) {
      toast(String(error), "err");
    }
  });
});

$("btnTheme").addEventListener("click", async () => {
  const next = (THEME_CYCLE.indexOf(themeMode) + 1) % THEME_CYCLE.length;
  themeMode = THEME_CYCLE[next];
  renderThemeButton();
  try {
    state = await invoke("set_theme", { theme: themeMode });
    applyTheme(state.runtime.theme);
  } catch (error) {
    toast(String(error), "err");
  }
});

api.event.listen("tapsay://theme", (event) => applyTheme(event.payload));
$("micSelect").addEventListener("change", () => {
  state.config.mic_device = $("micSelect").value;
  if (micTesting) stopMicTest();
  markDirty();
});

let micTesting = false;
let micCurrentPct = 0;
let micPeakPct = 0;
let micPeakHoldUntil = 0;
let micPeakTimer = null;

function renderMicPeak(pct) {
  const peakEl = $("micMeterPeak");
  if (!peakEl) return;
  if (pct <= 1) {
    peakEl.className = "mic-meter-peak";
    peakEl.style.setProperty("--vu-peak", "0%");
    return;
  }
  const clamped = Math.min(98, pct);
  peakEl.style.setProperty("--vu-peak", clamped + "%");
  let cls = "mic-meter-peak visible";
  if (pct >= 85) cls += " clip";
  else if (pct >= 68) cls += " warn";
  peakEl.className = cls;
}

function resetMicMeter() {
  micCurrentPct = 0;
  micPeakPct = 0;
  micPeakHoldUntil = 0;
  if (micPeakTimer) {
    clearInterval(micPeakTimer);
    micPeakTimer = null;
  }
  const fill = $("micMeterFill");
  if (fill) fill.style.setProperty("--vu-pct", "0%");
  renderMicPeak(0);
}

function setMicLevelPct(pct) {
  micCurrentPct = pct;
  const fill = $("micMeterFill");
  if (fill) fill.style.setProperty("--vu-pct", pct + "%");
  if (pct >= micPeakPct && pct > 0) {
    micPeakPct = pct;
    micPeakHoldUntil = Date.now() + 450;
    renderMicPeak(micPeakPct);
  }
  if (!micPeakTimer && micPeakPct > 0) {
    micPeakTimer = setInterval(() => {
      if (!micTesting) {
        clearInterval(micPeakTimer);
        micPeakTimer = null;
        return;
      }
      if (Date.now() > micPeakHoldUntil && micPeakPct > micCurrentPct) {
        micPeakPct = Math.max(micCurrentPct, micPeakPct - 3.5);
        renderMicPeak(micPeakPct);
        if (micPeakPct <= 0) {
          clearInterval(micPeakTimer);
          micPeakTimer = null;
        }
      }
    }, 50);
  }
}

/** Map linear RMS [0..1] to studio dBFS percentage (-54 dB -> 0%, -3 dB -> 100%). */
function rmsToVuPct(level) {
  const lv = Math.max(0, Math.min(1, Number(level) || 0));
  if (lv <= 0.002) return 0; // <= -54 dBFS noise floor
  const db = 20 * Math.log10(lv);
  return Math.max(0, Math.min(100, Math.round(((db + 54) / 51) * 100)));
}

async function stopMicTest(hintText) {
  micTesting = false;
  $("btnMicTest").textContent = T("测试麦克风", "Test Mic");
  resetMicMeter();
  if (hintText !== undefined) {
    $("micTestHint").textContent = hintText;
    $("micTestHint").className = "help";
  }
  try {
    await invoke("stop_mic_test");
  } catch (_) {}
}

$("btnMicTest").addEventListener("click", async () => {
  if (micTesting) {
    await stopMicTest(T("已停止测试", "Mic test stopped"));
    return;
  }
  micTesting = true;
  $("btnMicTest").textContent = T("停止测试", "Stop Test");
  $("micTestHint").textContent = T("正在监听麦克风，请说话（30 秒后自动停止）…", "Listening — speak into your mic (auto-stops after 30s)…");
  $("micTestHint").className = "help";
  try {
    await invoke("start_mic_test", { device: $("micSelect").value || "" });
  } catch (error) {
    micTesting = false;
    $("btnMicTest").textContent = T("测试麦克风", "Test Mic");
    resetMicMeter();
    $("micTestHint").textContent = String(error);
    $("micTestHint").className = "help error";
  }
});

api.event.listen("tapsay://mic-level", (event) => {
  const payload = event.payload || {};
  if (payload.error) {
    micTesting = false;
    $("btnMicTest").textContent = T("测试麦克风", "Test Mic");
    resetMicMeter();
    $("micTestHint").textContent = T("麦克风错误：", "Mic error: ") + payload.error;
    $("micTestHint").className = "help error";
    return;
  }
  if (payload.stopped) {
    micTesting = false;
    $("btnMicTest").textContent = T("测试麦克风", "Test Mic");
    resetMicMeter();
    $("micTestHint").textContent = T("测试已自动结束", "Mic test ended");
    $("micTestHint").className = "help";
    return;
  }
  if (!micTesting) return;
  setMicLevelPct(rmsToVuPct(payload.level));
});

function paintProxyType(type) {
  const t = (type || "http").toLowerCase() === "socks5" ? "socks5" : "http";
  document.querySelectorAll("#netProxyTypeChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.proxyType === t);
  });
  const inp = $("netProxyUrl");
  if (inp) {
    inp.placeholder =
      t === "socks5"
        ? T("127.0.0.1:1080（或 socks5://127.0.0.1:1080）", "127.0.0.1:1080 (or socks5://127.0.0.1:1080)")
        : T("127.0.0.1:7890（或 http://127.0.0.1:7890）", "127.0.0.1:7890 (or http://127.0.0.1:7890)");
  }
}

document.querySelectorAll("#netProxyTypeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const t = btn.dataset.proxyType;
    state.config.network = state.config.network || { proxy_enabled: false, proxy_type: "http", proxy_url: "" };
    state.config.network.proxy_type = t;
    const raw = ($("netProxyUrl").value || "").trim();
    if (t === "socks5" && /^https?:\/\//i.test(raw)) {
      const swapped = raw.replace(/^https?:\/\//i, "socks5://");
      $("netProxyUrl").value = swapped;
      state.config.network.proxy_url = swapped;
    } else if (t === "http" && /^socks5h?:\/\//i.test(raw)) {
      const swapped = raw.replace(/^socks5h?:\/\//i, "http://");
      $("netProxyUrl").value = swapped;
      state.config.network.proxy_url = swapped;
    }
    paintProxyType(t);
    const out = $("proxyTestResult");
    if (out) {
      out.hidden = true;
      out.textContent = "";
    }
    markDirty();
  });
});

onToggle("netProxyEnabled", (v) => {
  state.config.network = state.config.network || { proxy_enabled: false, proxy_type: "http", proxy_url: "" };
  state.config.network.proxy_enabled = v;
});
onInput("netProxyUrl", (v) => {
  const trimmed = v.trim();
  state.config.network = state.config.network || { proxy_enabled: false, proxy_type: "http", proxy_url: "" };
  state.config.network.proxy_url = trimmed;
  if (/^socks5h?:\/\//i.test(trimmed)) {
    state.config.network.proxy_type = "socks5";
    paintProxyType("socks5");
  } else if (/^https?:\/\//i.test(trimmed)) {
    state.config.network.proxy_type = "http";
    paintProxyType("http");
  }
});

$("btnTestProxy").addEventListener("click", async () => {
  const btn = $("btnTestProxy");
  const out = $("proxyTestResult");
  const url = ($("netProxyUrl").value || "").trim();
  const proxyType = (state && state.config && state.config.network && state.config.network.proxy_type) || "http";
  if (!url) {
    out.hidden = false;
    out.textContent = T("请先填写代理地址", "Enter a proxy URL first");
    out.className = "help asr-test-msg error";
    return;
  }
  btn.disabled = true;
  out.hidden = false;
  out.textContent = T("正在测试代理…", "Testing proxy…");
  out.className = "help asr-test-msg";
  try {
    const res = await invoke("test_proxy", { proxyUrl: url, proxyType });
    out.textContent = T(`代理可用（${res.ms} ms）`, `Proxy OK (${res.ms} ms)`);
    out.className = "help asr-test-msg ok";
  } catch (error) {
    out.textContent = T("测试失败：", "Failed: ") + error;
    out.className = "help asr-test-msg error";
  } finally {
    btn.disabled = false;
  }
});

$("btnTestAsr").addEventListener("click", async () => {
  const btn = $("btnTestAsr");
  const out = $("asrTestResult");
  const provider = (state && state.config && state.config.asr && state.config.asr.provider) || "doubao";
  btn.disabled = true;
  out.dataset.provider = provider;
  out.hidden = false;
  out.textContent = T("正在测试连接…", "Testing…");
  out.className = "help asr-test-msg";
  try {
    const res = await invoke("test_asr", { asr: state.config.asr, network: state.config.network });
    out.textContent = T(`连接正常（${res.ms} ms）`, `Connected (${res.ms} ms)`);
    out.className = "help asr-test-msg ok";
  } catch (error) {
    out.textContent = T("测试失败：", "Failed: ") + error;
    out.className = "help asr-test-msg error";
  } finally {
    btn.disabled = false;
  }
});

let latestUpdateUrl = "";
$("btnCheckUpdate").addEventListener("click", async () => {
  const btn = $("btnCheckUpdate");
  const status = $("updateStatus");
  const link = $("btnUpdateLink");
  btn.disabled = true;
  btn.textContent = T("检查中…", "Checking…");
  status.hidden = false;
  status.className = "help";
  status.textContent = T("正在连接 GitHub Releases…", "Contacting GitHub Releases…");
  link.hidden = true;
  try {
    const res = await invoke("check_update");
    if (res && res.has_update) {
      latestUpdateUrl = res.url || "https://github.com/vigilancez/TapSay/releases/latest";
      status.textContent = T(
        `发现新版本 ${res.tag}（当前 v${res.current}）`,
        `New version ${res.tag} available (current v${res.current})`
      );
      link.textContent = T("前往下载 →", "Download →");
      link.hidden = false;
    } else {
      status.textContent = T(
        `当前已是最新版本（v${(res && res.current) || ""}）`,
        `You are on the latest version (v${(res && res.current) || ""})`
      );
    }
  } catch (error) {
    status.textContent = String(error);
    status.className = "help error";
  } finally {
    btn.disabled = false;
    btn.textContent = T("检查更新", "Check for Updates");
  }
});

$("btnUpdateLink").addEventListener("click", () => {
  if (latestUpdateUrl) {
    invoke("open_url", { url: latestUpdateUrl }).catch((e) => toast(String(e), "err"));
  }
});

onToggle("btEnabled", (v) => (state.config.bt_enabled = v));
onToggle("lanEnabled", (v) => (state.config.lan_enabled = v));
onInput("lanPort", (v) => (state.config.lan_port = Number(v) || 47654));
$("lanAddress").addEventListener("change", () => {
  state.config.lan_host = $("lanAddress").value;
  updateLanHint();
  markDirty();
});
onToggle("historyEnabled", (v) => {
  state.config.history_enabled = v;
  syncHistoryEnabledUi(v);
  paintHistory();
});
onInput("historyLimit", (v) => (state.config.history_limit = Number(v) || 500));
$("historyRetention").addEventListener("change", () => {
  state.config.history_retention_days = Number($("historyRetention").value);
  markDirty();
});
onToggle("autostartToggle", (v) => (state.config.autostart = v));
onToggle("runAsAdminToggle", (v) => (state.config.run_as_admin = v));
onToggle("rdpCompatToggle", (v) => (state.config.rdp_hotkey_compat = v));

document.querySelectorAll("#overlayLayoutChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    if (!state || !state.config) return;
    const nextLayout = btn.dataset.overlayLayout;
    state.config.overlay_layout = nextLayout;
    if (
      (state.config.overlay_visualizer === "meter_vertical" ||
        state.config.overlay_visualizer === "meter_vertical_mono") &&
      nextLayout !== "left" &&
      nextLayout !== "right"
    ) {
      state.config.overlay_visualizer = "wave";
    }
    paintOverlayAppearance(state.config);
    markDirty();
    syncOverlayPreview();
  });
});

document.querySelectorAll("#overlayVizChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    if (!state || !state.config || btn.disabled) return;
    state.config.overlay_visualizer = btn.dataset.overlayViz;
    paintOverlayAppearance(state.config);
    markDirty();
    syncOverlayPreview();
  });
});

document.querySelectorAll("#overlayPreviewModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    overlayPreviewMode = btn.dataset.previewMode || "multiline";
    if (state && state.config) {
      paintOverlayAppearance(state.config);
    }
    syncOverlayPreview();
  });
});

window.addEventListener("focus", syncOverlayPreview);
window.addEventListener("blur", stopOverlayPreview);
document.addEventListener("visibilitychange", syncOverlayPreview);

$("hotwordInput").addEventListener("keydown", (event) => {
  if (event.key !== "Enter") return;
  const input = $("hotwordInput");
  const word = input.value.trim();
  if (!word) return;
  state.config.hotwords = state.config.hotwords || [];
  if (!state.config.hotwords.includes(word)) {
    state.config.hotwords.push(word);
    paintHotwords();
    markDirty();
  }
  input.value = "";
});

$("hotwords").addEventListener("click", (event) => {
  const index = event.target.dataset && event.target.dataset.index;
  if (index === undefined) return;
  state.config.hotwords.splice(Number(index), 1);
  paintHotwords();
  markDirty();
});

onToggle("aiEnabled", (v) => (state.config.ai.enabled = v));
onToggle("aiKeyboardEnabled", (v) => {
  state.config.ai.keyboard_enabled = v;
  paintAiTriggerMode(state.config.ai);
});
document.querySelectorAll("#aiTriggerModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.config.ai.trigger_mode = btn.dataset.aiTriggerMode;
    paintAiTriggerMode(state.config.ai);
    markDirty();
  });
});
document.querySelectorAll("#aiPressModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.config.ai.press_mode = btn.dataset.aiPressMode;
    paintAiTriggerMode(state.config.ai);
    markDirty();
  });
});
document.querySelectorAll("#hwTriggerModeChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    const hw = ensureHwConfig();
    hw.trigger_mode = btn.dataset.hwTriggerMode;
    paintHardwareTriggerMode(hw.trigger_mode);
    markDirty();
  });
});
onInput("aiDeepseekBase", (v) => (state.config.ai.deepseek.base_url = v.trim()));
onInput("aiDeepseekKey", (v) => (state.config.ai.deepseek.api_key = v.trim()));
onInput("aiDeepseekModel", (v) => (state.config.ai.deepseek.model = v.trim()));
onInput("aiOpenaiBase", (v) => (state.config.ai.openai.base_url = v.trim()));
onInput("aiOpenaiKey", (v) => (state.config.ai.openai.api_key = v.trim()));
onInput("aiOpenaiModel", (v) => (state.config.ai.openai.model = v.trim()));
onInput("aiCustomName", (v) => {
  const cur = (state.config.ai.custom_presets || []).find((p) => p.id === state.config.ai.preset);
  if (!cur) return;
  cur.name = v;
  const activeBtn = $("aiPresetChips").querySelector(`button[data-ai-preset="${cur.id}"]`);
  if (activeBtn) activeBtn.textContent = v.trim() || T("未命名风格", "Untitled Style");
  paintHistory();
});
onInput("aiPromptBox", (v) => {
  const cur = (state.config.ai.custom_presets || []).find((p) => p.id === state.config.ai.preset);
  if (cur) {
    cur.prompt = v;
  }
});

document.querySelectorAll("#aiProviderChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.config.ai.provider = btn.dataset.aiProvider;
    paintAi(state.config.ai);
    markDirty();
  });
});

$("aiPresetChips").addEventListener("click", (event) => {
  const btn = event.target.closest("button");
  if (!btn) return;
  if (btn.dataset.addPreset) {
    state.config.ai.custom_presets = state.config.ai.custom_presets || [];
    const n = state.config.ai.custom_presets.length + 1;
    const id = "custom_" + Date.now().toString(36) + "_" + Math.random().toString(36).slice(2, 6);
    state.config.ai.custom_presets.push({
      id,
      name: T(`自定义风格 ${n}`, `Custom Style ${n}`),
      prompt: "",
    });
    state.config.ai.preset = id;
    paintAi(state.config.ai);
    paintHistory();
    markDirty();
    $("aiCustomName").focus();
    $("aiCustomName").select();
    return;
  }
  if (btn.dataset.aiPreset) {
    state.config.ai.preset = btn.dataset.aiPreset;
    paintAi(state.config.ai);
    markDirty();
  }
});

$("btnDeleteAiPreset").addEventListener("click", () => {
  const list = state.config.ai.custom_presets || [];
  const idx = list.findIndex((p) => p.id === state.config.ai.preset);
  if (idx < 0) return;
  list.splice(idx, 1);
  state.config.ai.preset = "daily";
  paintAi(state.config.ai);
  paintHistory();
  markDirty();
});

let activeCaptureTarget = null;

function eventToWin32Vk(event) {
  switch (event.code) {
    case "Escape":
      return 0;
    case "AltLeft":
      return 0xa4;
    case "AltRight":
      return 0xa5;
    case "ControlLeft":
      return 0xa2;
    case "ControlRight":
      return 0xa3;
    case "ShiftLeft":
      return 0xa0;
    case "ShiftRight":
      return 0xa1;
    case "ContextMenu":
      return 0x5d;
    case "CapsLock":
      return 0x14;
    case "Pause":
      return 0x13;
    case "ScrollLock":
      return 0x91;
    case "Insert":
      return 0x2d;
    case "Home":
      return 0x24;
    case "PageUp":
      return 0x21;
    case "PageDown":
      return 0x22;
    case "Backquote":
      return 0xc0;
    default:
      break;
  }
  const kc = event.keyCode || 0;
  // Fallback for modifier keys if event.code wasn't matched
  if (kc === 18) return event.location === 2 ? 0xa5 : 0xa4;
  if (kc === 17) return event.location === 2 ? 0xa3 : 0xa2;
  if (kc === 16) return event.location === 2 ? 0xa1 : 0xa0;
  return kc;
}

async function stopCapture(vk) {
  const target = activeCaptureTarget;
  if (!target) return;
  activeCaptureTarget = null;
  window.removeEventListener("keydown", onCaptureKeyDown, true);
  $("btnHotkey").textContent = T("修改", "Change");
  $("btnAiHotkey").textContent = T("修改", "Change");
  try {
    const res = await invoke("finish_hotkey_capture", { vk, target });
    if (!res || res.cancelled) {
      toast(T("已取消修改", "Cancelled"), "ok");
      return;
    }
    if (target === "ai") {
      if (res.conflict) {
        toast(T("AI 触发键不能与主触发键相同", "AI trigger key cannot match primary hotkey"), "err");
        return;
      }
      if (res.vk) {
        state.config.ai.hotkey_vk = res.vk;
        state.runtime.ai_hotkey_name = res.name;
        $("aiHotkeyName").textContent = KN(res.name);
        toast(T("AI 触发键已改为 " + res.name, "AI hotkey set to " + KN(res.name)), "ok");
      }
    } else if (res.vk) {
      state.config.hotkey_vk = res.vk;
      state.config.hotkey_enabled = true;
      state.runtime.hotkey_name = res.name;
      $("hotkeyName").textContent = KN(res.name);
      $("hotkeyState").textContent = T("触发键 ", "Hotkey: ") + KN(res.name);
      toast(T("触发键已改为 " + res.name, "Hotkey set to " + KN(res.name)), "ok");
    }
  } catch (e) {
    toast(String(e), "err");
  }
}

function onCaptureKeyDown(event) {
  if (!activeCaptureTarget) return;
  event.preventDefault();
  event.stopPropagation();
  if (event.repeat) return;
  const vk = eventToWin32Vk(event);
  if (vk === 0 || vk > 0) {
    stopCapture(vk);
  }
}

async function startCapture(target) {
  if (activeCaptureTarget === target) {
    await stopCapture(0);
    return;
  }
  if (activeCaptureTarget) {
    await stopCapture(0);
  }
  activeCaptureTarget = target;
  const btn = target === "ai" ? $("btnAiHotkey") : $("btnHotkey");
  btn.blur();
  btn.textContent = T("按下新键…", "Press a key…");
  try {
    await invoke("begin_hotkey_capture", { target });
    window.addEventListener("keydown", onCaptureKeyDown, true);
  } catch (e) {
    activeCaptureTarget = null;
    btn.textContent = T("修改", "Change");
    toast(String(e), "err");
  }
}

$("btnAiHotkey").addEventListener("click", () => startCapture("ai"));

$("btnTestAi").addEventListener("click", async () => {
  const btn = $("btnTestAi");
  const out = $("aiTestResult");
  btn.disabled = true;
  out.textContent = T("正在请求模型测试…", "Testing model connection…");
  out.className = "help";
  try {
    const res = await invoke("test_ai_polish", { ai: state.config.ai, network: state.config.network });
    out.textContent = T(`连通成功（${res.ms} ms）：${res.output}`, `Connected (${res.ms} ms): ${res.output}`);
    out.className = "help";
  } catch (error) {
    out.textContent = T("测试失败：", "Failed: ") + error;
    out.className = "help error";
  } finally {
    btn.disabled = false;
  }
});

$("btnHotkey").addEventListener("click", () => startCapture("primary"));

$("btnSave").addEventListener("click", save);

window.addEventListener("keydown", (event) => {
  if (activeCaptureTarget || recordingHwSlot) return;
  const modal = $("unsavedModal");
  if (modal && !modal.hidden) {
    if (event.key === "Escape") {
      event.preventDefault();
      hideUnsavedModal();
    }
    return;
  }
  if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "s") {
    event.preventDefault();
    save();
  }
});

async function save() {
  if (saving) return false;
  saving = true;
  updateSaveButton();
  let ok = false;
  try {
    state = await invoke("save_config", { config: state.config });
    dirty = false;
    ok = true;
    paint();
    toast(T("已保存", "Saved"), "ok");
  } catch (error) {
    toast(String(error), "err");
  } finally {
    saving = false;
    updateSaveButton();
  }
  return ok;
}

$("btnClearHistory").addEventListener("click", async () => {
  state = await invoke("clear_history");
  paintHistory();
  toast(T("历史已清空", "History cleared"), "ok");
});

// ------------------------------------------------------------------ backup
let pendingImportPath = null;

function clearImportPreview() {
  pendingImportPath = null;
  const box = $("importPreview");
  if (box) box.hidden = true;
}

$("btnExportBackup").addEventListener("click", async () => {
  const options = {
    settings: $("expSettings").checked,
    asr: $("expAsr").checked,
    hotwords: $("expHotwords").checked,
    history: $("expHistory").checked,
  };
  if (!options.settings && !options.asr && !options.hotwords && !options.history) {
    toast(T("请至少勾选一项要导出的数据", "Select at least one item to export"), "err");
    return;
  }
  const btn = $("btnExportBackup");
  btn.disabled = true;
  try {
    const res = await invoke("export_backup", { options });
    if (res && !res.cancelled) {
      toast(T("备份已导出", "Backup exported"), "ok");
    }
  } catch (error) {
    toast(String(error), "err");
  } finally {
    btn.disabled = false;
  }
});

$("btnPickBackup").addEventListener("click", async () => {
  const btn = $("btnPickBackup");
  btn.disabled = true;
  try {
    const res = await invoke("pick_backup_for_import");
    if (!res || res.cancelled || !res.preview) return;
    const p = res.preview;
    pendingImportPath = p.path;
    $("impFileName").textContent = p.file_name || p.path;
    $("impExportedAt").textContent = p.exported_at
      ? T(`${p.exported_at}（v${p.app_version || "?"}）`, `${p.exported_at} (v${p.app_version || "?"})`)
      : "—";
    const parts = [];
    if (p.has_settings) parts.push(T("应用设置", "App settings"));
    if (p.has_asr) parts.push(T("AI 服务与 API Key", "ASR & AI keys"));
    if (p.has_hotwords) parts.push(T(`自定义热词（${p.hotwords_count} 条）`, `Hotwords (${p.hotwords_count})`));
    if (p.has_history) {
      parts.push(
        T(
          `识别历史（${p.history_count} 条，将合并去重）`,
          `History (${p.history_count}, merged & deduplicated)`
        )
      );
    }
    $("impModules").textContent = parts.join(T("、", ", ")) || T("无", "None");
    $("importPreview").hidden = false;
  } catch (error) {
    clearImportPreview();
    toast(String(error), "err");
  } finally {
    btn.disabled = false;
  }
});

$("btnCancelImport").addEventListener("click", () => {
  clearImportPreview();
});

$("btnConfirmImport").addEventListener("click", async () => {
  if (!pendingImportPath) return;
  const btn = $("btnConfirmImport");
  btn.disabled = true;
  try {
    const res = await invoke("apply_backup", { path: pendingImportPath });
    if (res && res.state) {
      state = res.state;
      dirty = false;
      updateSaveButton();
      paint();
      applyTheme(state.runtime.theme);
      themeMode = state.config.theme === "light" ? "light" : "dark";
      renderThemeButton();
    }
    clearImportPreview();
    const partMap = {
      应用设置: T("应用设置", "App settings"),
      "AI 服务与 API Key": T("AI 服务与 API Key", "ASR & AI keys"),
      自定义热词: T("自定义热词", "Hotwords"),
      识别历史: T("识别历史", "History"),
    };
    const parts = (res && res.parts ? res.parts : []).map((k) => partMap[k] || k).join(T("、", ", "));
    toast(parts ? T(`已导入：${parts}`, `Imported: ${parts}`) : T("导入完成", "Import completed"), "ok");
  } catch (error) {
    toast(String(error), "err");
  } finally {
    btn.disabled = false;
  }
});

function findHistoryItem(id) {
  return (state.history || []).find((it, i) => (it.id || String(i)) === id);
}

$("historyList").addEventListener("click", async (event) => {
  const btn = event.target.closest("button");
  if (!btn) return;

  if (btn.dataset.toggleRaw !== undefined) {
    const id = btn.dataset.toggleRaw;
    if (expandedHistory.has(id)) {
      expandedHistory.delete(id);
    } else {
      expandedHistory.add(id);
    }
    paintHistory();
    return;
  }

  if (btn.dataset.deleteHistory !== undefined) {
    const id = btn.dataset.deleteHistory;
    btn.disabled = true;
    try {
      state = await invoke("delete_history_item", { id });
      expandedHistory.delete(id);
      paintHistory();
      toast(T("已删除", "Deleted"), "ok");
    } catch (error) {
      btn.disabled = false;
      toast(String(error), "err");
    }
    return;
  }

  if (btn.dataset.retype !== undefined) {
    const item = findHistoryItem(btn.dataset.retype);
    if (!item) return;
    try {
      await invoke("retype", { text: item.text });
    } catch (error) {
      toast(String(error), "err");
    }
    return;
  }

  if (btn.dataset.retypeRaw !== undefined) {
    const item = findHistoryItem(btn.dataset.retypeRaw);
    if (!item || !item.raw_text) return;
    try {
      await invoke("retype", { text: item.raw_text });
    } catch (error) {
      toast(String(error), "err");
    }
    return;
  }

  if (btn.dataset.repolish !== undefined) {
    const id = btn.dataset.repolish;
    const select = Array.from($("historyList").querySelectorAll("select[data-preset-for]")).find(
      (el) => el.dataset.presetFor === id
    );
    const preset = select ? select.value : "daily";
    const origLabel = btn.textContent;
    btn.disabled = true;
    btn.textContent = T("整理中…", "Polishing…");
    try {
      state = await invoke("polish_history_item", { id, preset });
      expandedHistory.add(id);
      paintHistory();
      const pName = presetLabelOf(preset) || preset;
      toast(T("已按「" + pName + "」重新整理", "Re-polished with \"" + pName + "\""), "ok");
    } catch (error) {
      btn.disabled = false;
      btn.textContent = origLabel;
      toast(String(error), "err");
    }
  }
});

let resetArmed = false;
$("btnResetPair").addEventListener("click", async () => {
  if (!resetArmed) {
    resetArmed = true;
    $("btnResetPair").textContent = T("再点一次确认重置", "Click again to confirm");
    setTimeout(() => {
      resetArmed = false;
      $("btnResetPair").textContent = T("重新生成配对密钥", "Reset Pairing Secret");
    }, 4000);
    return;
  }
  resetArmed = false;
  $("btnResetPair").textContent = T("重新生成配对密钥", "Reset Pairing Secret");
  try {
    state = await invoke("reset_pairing");
    paint();
    toast(T("已重新生成，请用手机重新扫码", "Pairing secret reset — re-scan QR on your phone"), "ok");
  } catch (error) {
    toast(String(error), "err");
  }
});

$("adminState").addEventListener("click", () => {
  if (state && state.runtime && !state.runtime.admin) {
    selectTab("general");
  }
});

$("btnOpenData").addEventListener("click", () => invoke("open_log_folder").catch((e) => toast(String(e), "err")));
$("btnRestartAdmin").addEventListener("click", () =>
  invoke("restart_as_admin").catch((e) => toast(String(e), "err"))
);
$("btnQuit").addEventListener("click", () => invoke("quit_app"));

api.event.listen("tapsay://hotkey", (event) => {
  const payload = event.payload || {};
  $("btnHotkey").textContent = T("修改", "Change");
  if (payload.cancelled) {
    toast(T("已取消修改", "Cancelled"), "ok");
    return;
  }
  if (payload.vk) {
    state.config.hotkey_vk = payload.vk;
    state.config.hotkey_enabled = true;
    state.runtime.hotkey_name = payload.name;
    $("hotkeyName").textContent = KN(payload.name);
    $("hotkeyState").textContent = T("触发键 ", "Hotkey: ") + KN(payload.name);
    toast(T("触发键已改为 " + payload.name, "Hotkey set to " + KN(payload.name)), "ok");
  }
});

api.event.listen("tapsay://ai-hotkey", (event) => {
  const payload = event.payload || {};
  $("btnAiHotkey").textContent = T("修改", "Change");
  if (payload.cancelled) {
    toast(T("已取消修改", "Cancelled"), "ok");
    return;
  }
  if (payload.conflict) {
    toast(T("AI 触发键不能与主触发键相同", "AI trigger key cannot match primary hotkey"), "err");
    return;
  }
  if (payload.vk) {
    state.config.ai.hotkey_vk = payload.vk;
    state.runtime.ai_hotkey_name = payload.name;
    $("aiHotkeyName").textContent = KN(payload.name);
    toast(T("AI 触发键已改为 " + payload.name, "AI hotkey set to " + KN(payload.name)), "ok");
  }
});

// ------------------------------------------------------------------ hardware deck UI
onToggle("hwEnabled", (v) => (ensureHwConfig().enabled = v));
onToggle("hwInvertKnob", (v) => (ensureHwConfig().invert_knob = v));
onToggle("hwLedEnabled", (v) => (ensureHwConfig().led_enabled = v));
onToggle("hwSwapRg", (v) => (ensureHwConfig().swap_rgb_rg = v));
$("hwLedBrightness").addEventListener("input", () => {
  const v = Number($("hwLedBrightness").value) || 0;
  ensureHwConfig().led_brightness = v;
  $("hwLedBrightnessVal").textContent = v + "%";
  markDirty();
});
$("btnTestHwLed").addEventListener("click", () => {
  invoke("test_hw_led").catch((e) => toast(String(e), "err"));
});

let recordingHwSlot = null;
function formatShortcutEvent(e) {
  const mods = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Win");
  const k = e.key;
  if (["Control", "Alt", "Shift", "Meta"].includes(k)) return null;
  const map = {
    " ": "Space",
    Escape: "Esc",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Delete: "Delete",
    Backspace: "Backspace",
    Enter: "Enter",
    Tab: "Tab",
  };
  let main = map[k] || (k.length === 1 ? k.toUpperCase() : k);
  return mods.length ? mods.join("+") + "+" + main : main;
}

window.addEventListener(
  "keydown",
  (e) => {
    if (!recordingHwSlot) return;
    e.preventDefault();
    e.stopPropagation();
    const spec = formatShortcutEvent(e);
    if (!spec) return;
    const slot = recordingHwSlot;
    recordingHwSlot = null;
    ensureHwConfig()[slot].param = spec;
    paintHardware();
    markDirty();
    toast(T("已录入快捷键：" + spec, "Recorded shortcut: " + spec), "ok");
  },
  true
);

$("hwMapList").addEventListener("change", (e) => {
  const sel = e.target.closest("select[data-hw-kind]");
  if (!sel) return;
  const slot = sel.dataset.hwKind;
  const hw = ensureHwConfig();
  hw[slot] = hw[slot] || { kind: "none", param: "" };
  hw[slot].kind = sel.value;
  if (sel.value === "key" && !hw[slot].param) hw[slot].param = "Enter";
  paintHardware();
  markDirty();
});

$("hwMapList").addEventListener("input", (e) => {
  const inp = e.target.closest("input[data-hw-param]");
  if (!inp) return;
  const slot = inp.dataset.hwParam;
  const hw = ensureHwConfig();
  hw[slot] = hw[slot] || { kind: "none", param: "" };
  hw[slot].param = inp.value;
  paintHardwareCallouts(hw);
  markDirty();
});

document.querySelectorAll("[data-hw-jump]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const slot = btn.dataset.hwJump;
    const row = document.querySelector(`.hw-map-row[data-hw-row="${slot}"]`);
    if (!row) return;
    row.scrollIntoView({ behavior: "smooth", block: "center" });
    row.classList.remove("pulse");
    void row.offsetWidth;
    row.classList.add("pulse");
    setTimeout(() => row.classList.remove("pulse"), 900);
  });
});

$("hwMapList").addEventListener("click", async (e) => {
  const recBtn = e.target.closest("button[data-hw-rec]");
  if (recBtn) {
    const slot = recBtn.dataset.hwRec;
    if (recordingHwSlot === slot) {
      recordingHwSlot = null;
      recBtn.textContent = T("录入", "Record");
      return;
    }
    recordingHwSlot = slot;
    recBtn.textContent = T("请按键…", "Press…");
    return;
  }
  const browseBtn = e.target.closest("button[data-hw-browse]");
  if (browseBtn) {
    const slot = browseBtn.dataset.hwBrowse;
    try {
      const picked = await invoke("pick_hw_app");
      if (picked) {
        ensureHwConfig()[slot].param = picked;
        paintHardware();
        markDirty();
      }
    } catch (err) {
      toast(String(err), "err");
    }
  }
});

let knobSpinTimer = null;
api.event.listen("tapsay://hw-status", (event) => {
  if (!state) return;
  state.hardware = event.payload || {};
  paintHardwareStatus(state.hardware);
});

api.event.listen("tapsay://hw-event", (event) => {
  const p = event.payload || {};
  const mask = Number(p.mask) || 0;
  const delta = Number(p.delta) || 0;
  const k1On = (mask & 1) !== 0;
  const k2On = (mask & 2) !== 0;
  const k3On = (mask & 4) !== 0;
  const knOn = (mask & 8) !== 0;
  const k1 = $("hwVisK1");
  const k2 = $("hwVisK2");
  const k3 = $("hwVisK3");
  const knob = $("hwVisKnob");
  const dir = $("hwVisDir");
  if (k1) k1.classList.toggle("active", k1On);
  if (k2) k2.classList.toggle("active", k2On);
  if (k3) k3.classList.toggle("active", k3On);
  if (knob) knob.classList.toggle("active", knOn);
  $("hwCallK1")?.classList.toggle("active", k1On);
  $("hwCallK2")?.classList.toggle("active", k2On);
  $("hwCallK3")?.classList.toggle("active", k3On);
  $("hwCallKnobPress")?.classList.toggle("active", knOn);
  document.querySelector('.hw-map-row[data-hw-row="key1"]')?.classList.toggle("pulse", k1On);
  document.querySelector('.hw-map-row[data-hw-row="key2"]')?.classList.toggle("pulse", k2On);
  document.querySelector('.hw-map-row[data-hw-row="key3"]')?.classList.toggle("pulse", k3On);
  document.querySelector('.hw-map-row[data-hw-row="knob_press"]')?.classList.toggle("pulse", knOn);
  if (delta !== 0 && knob && dir) {
    knob.classList.add("spin");
    dir.textContent = delta > 0 ? "↻" : "↺";
    $("hwCallKnobSpin")?.classList.add("active");
    const spinRowKey = delta > 0 ? "knob_cw" : "knob_ccw";
    document.querySelector(`.hw-map-row[data-hw-row="${spinRowKey}"]`)?.classList.add("pulse");
    if (knobSpinTimer) clearTimeout(knobSpinTimer);
    knobSpinTimer = setTimeout(() => {
      knob.classList.remove("spin");
      dir.textContent = "";
      $("hwCallKnobSpin")?.classList.remove("active");
      document.querySelector('.hw-map-row[data-hw-row="knob_cw"]')?.classList.remove("pulse");
      document.querySelector('.hw-map-row[data-hw-row="knob_ccw"]')?.classList.remove("pulse");
    }, 360);
  }
});

api.event.listen("tapsay://history-changed", (event) => {
  if (!state) return;
  const next = Array.isArray(event.payload) ? event.payload : [];
  if (expandedHistory.size > 0 && Array.isArray(state.history) && state.history.length > 0) {
    const prevTop = state.history[0];
    const shift = next.findIndex((it) => it.at === prevTop.at && it.text === prevTop.text);
    if (shift > 0) {
      const shifted = new Set();
      expandedHistory.forEach((idx) => {
        if (idx + shift < next.length) shifted.add(idx + shift);
      });
      expandedHistory.clear();
      shifted.forEach((idx) => expandedHistory.add(idx));
    } else if (shift < 0) {
      expandedHistory.clear();
    }
  }
  state.history = next;
  paintHistory();
});

api.event.listen("tapsay://config-changed", async () => {
  if (dirty) return;
  try {
    state = await invoke("get_state");
    paint();
  } catch (_) {}
});

// ------------------------------------------------------------------ boot

(async function boot() {
  try {
    state = await invoke("get_state");
    paint();
    if (state.runtime && state.runtime.asr_configured === false) {
      selectTab("asr");
    } else {
      selectTab("history");
    }
  } catch (error) {
    toast(T("读取配置失败：", "Failed to load settings: ") + error, "err");
  } finally {
    requestAnimationFrame(() => invoke("show_settings").catch(() => {}));
  }
})();
