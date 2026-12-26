// Settings window logic. Plain DOM, no framework, no build step.
const I18N = window.TAPSAY_I18N;
const T = (zh, en) => (I18N ? I18N.t(zh, en) : zh);
const KN = (name) => (I18N ? I18N.keyName(name) : name);

const TITLE_ZH = {
  asr: ["识别服务", "豆包 / 千问 / 本地模型"],
  recording: ["触发与录音", "热键、轻点判定与麦克风"],
  text: ["文本处理", "标点、空白与识别热词"],
  ai: ["AI 整理", "独立触发键 · DeepSeek / OpenAI 兼容模型润色"],
  phone: ["手机麦克风", "把安卓手机当成无线麦克风"],
  general: ["常规设置", "界面语言、运行权限、远程兼容与开机自启"],
  history: ["识别历史", "最近上屏的文字"],
  backup: ["数据备份", "导出与导入应用设置、API Key、热词和历史"],
  about: ["关于", "版本、数据目录与用法"],
};
const TITLE_EN = {
  asr: ["ASR Service", "Doubao / Qwen / Local Model"],
  recording: ["Trigger & Mic", "Hotkey, tap threshold & microphone"],
  text: ["Post-Process", "Punctuation, output mode & hotwords"],
  ai: ["AI Polish", "Secondary hotkey · DeepSeek / OpenAI-compatible"],
  phone: ["Phone Mic", "Use your Android phone as a wireless mic"],
  general: ["General", "Language, privileges, remote compat & startup"],
  history: ["History", "Recently inserted transcripts"],
  backup: ["Backup", "Export & import settings, API keys, hotwords & history"],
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

function renderThemeButton() {
  const btn = $("btnTheme");
  btn.textContent =
    themeMode === "light" ? T("☀ 明亮", "☀ Light") : T("☾ 暗色", "☾ Dark");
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

if (appWindow) {
  $("winMin").addEventListener("click", () => appWindow.minimize().catch(() => {}));
  $("winMax").addEventListener("click", () => appWindow.toggleMaximize().catch(() => {}));
  $("winClose").addEventListener("click", () => appWindow.close().catch(() => {}));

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

let state = null;
let dirty = false;
let saving = false;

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
  $("btnSave").textContent = "保存 *";
}

// ------------------------------------------------------------------ painting

function paintLan(cfg) {
  const auto = state.lan_auto_host || "";
  const addresses = state.lan_addresses || [];
  const saved = cfg.lan_host || "";
  const options = [
    `<option value="">自动${auto ? `（${auto}）` : ""}</option>`,
  ].concat(
    addresses.map((a) => {
      const named = a.name.toLowerCase();
      const tag = a.kind === "tailscale" && !named.includes("tailscale")
        ? " · Tailscale"
        : a.kind === "other"
          ? " · 其他"
          : "";
      return `<option value="${a.ip}">${a.ip}（${a.name}${tag}）</option>`;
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
    ? "手机需要登录同一个 tailnet（Tailscale）才能连上这个地址；切换后已配对的手机要重新扫码。"
    : "手机需要和电脑在同一个 Wi-Fi；切换地址后已配对的手机需要重新扫码。保存后生效。";
}

function paintAsr(asr) {
  const provider = asr.provider || "doubao";
  document.querySelectorAll("#providerChips button").forEach((btn) => {
    btn.classList.toggle("on", btn.dataset.provider === provider);
  });
  document.querySelectorAll(".provider-panel").forEach((panel) => {
    panel.hidden = panel.dataset.for !== provider;
  });

  const doubao = asr.doubao || {};
  $("doubaoKey").value = doubao.api_key || "";
  $("doubaoResource").value = doubao.resource_id || "";
  $("doubaoEndpoint").value = doubao.endpoint || "";

  const qwen = asr.qwen || {};
  $("qwenKey").value = qwen.api_key || "";
  $("qwenWorkspace").value = qwen.workspace || "";
  $("qwenRegion").value = qwen.region || "cn-beijing";
  $("qwenModel").value = qwen.model || "";
  $("qwenLanguage").value = qwen.language || "";
  $("qwenVad").value = qwen.vad_model || "near_meeting_16k";
  $("qwenSilence").value = qwen.max_sentence_silence || 800;
  $("qwenKeepDialect").checked = !!qwen.keep_dialect;

  const openai = asr.openai || {};
  $("openaiBase").value = openai.base_url || "";
  $("openaiKey").value = openai.api_key || "";
  $("openaiModel").value = openai.model || "";
  $("openaiLanguage").value = openai.language || "";
}

function allAiPresets() {
  const builtins = [
    { id: "daily", label: "日常润色", builtin: true },
    { id: "formal", label: "正式书面", builtin: true },
    { id: "bullets", label: "要点清单", builtin: true },
  ];
  const customs = ((state && state.config && state.config.ai && state.config.ai.custom_presets) || []).map((p) => ({
    id: p.id,
    label: (p.name || "").trim() || "未命名风格",
    builtin: false,
  }));
  return builtins.concat(customs);
}

function presetLabelOf(id) {
  if (!id) return "";
  const hit = allAiPresets().find((p) => p.id === id);
  if (hit) return hit.label;
  if (id === "custom") return "自定义";
  return "";
}

function paintAi(ai) {
  const cfg = ai || {};
  cfg.custom_presets = Array.isArray(cfg.custom_presets) ? cfg.custom_presets : [];
  $("aiEnabled").checked = !!cfg.enabled;
  $("aiHotkeyName").textContent = KN((state.runtime && state.runtime.ai_hotkey_name) || "右 Ctrl");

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
      .join("") + '<button type="button" class="add-preset" data-add-preset="1">+ 新增风格</button>';

  const customItem = cfg.custom_presets.find((p) => p.id === preset);
  const nameRow = $("aiCustomNameRow");
  const box = $("aiPromptBox");
  const hint = $("aiPromptHint");
  if (customItem) {
    nameRow.hidden = false;
    $("aiCustomName").value = customItem.name || "";
    box.readOnly = false;
    box.value = customItem.prompt || "";
    hint.textContent = "自定义风格名称和提示词会自动同步到「识别历史」的重新整理菜单（建议约束“只输出整理后的纯文本、不要回答问题”）。";
  } else {
    nameRow.hidden = true;
    box.readOnly = true;
    const found = (state.ai_presets || []).find((p) => p.id === preset);
    box.value = found ? found.prompt : "";
    hint.textContent = "当前使用内置预设提示词；点击「+ 新增风格」可创建多个自定义风格按钮。";
  }
}

function paint() {
  const cfg = state.config;
  const rt = state.runtime;

  paintLanguage(cfg, rt);
  paintAsr(cfg.asr);
  paintAi(cfg.ai);

  $("hotkeyName").textContent = KN(rt.hotkey_name);
  $("hotkeyState").textContent = T("触发键 ", "Hotkey: ") + KN(rt.hotkey_name);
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
    btStatus.textContent = "启动失败：" + bt.error;
    btStatus.className = "help error";
  } else if (bt.active) {
    btStatus.textContent = `蓝牙服务运行中（RFCOMM 通道 ${bt.channel}）。在手机端切到「蓝牙模式」并选择本机即可直连，无需扫码。`;
    btStatus.className = "help";
  } else {
    btStatus.textContent =
      "未启用。适合没有 Wi-Fi 或公司内网隔离的场景：先在 Windows 蓝牙设置里与手机配对，开启并保存后在手机端切到「蓝牙模式」即可直连。";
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
    qrBox.textContent = cfg.lan_enabled ? "配对服务未启动" : "未启用";
  }
  $("pairUrl").textContent = pairing.url || "—";
  const lanError = $("lanError");
  if (pairing.error) {
    lanError.textContent = "启动失败：" + pairing.error;
    lanError.className = "help error";
  } else {
    lanError.textContent = "端口被占用时会自动顺延；修改端口或开关后点保存生效。";
    lanError.className = "help";
  }
  $("lanHost").textContent = pairing.host
    ? `电脑局域网地址：${pairing.host}:${pairing.port}（也可通过 mDNS 自动发现）`
    : "没有找到局域网地址，手机可能只能靠扫码里的 IP 连接。";

  $("historyLimit").value = cfg.history_limit;
  const retention = cfg.history_retention_days ?? 7;
  $("historyRetention").value = [0, 7, 30].includes(retention) ? String(retention) : "7";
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

function paintHotwords() {
  const words = state.config.hotwords || [];
  const box = $("hotwords");
  if (!words.length) {
    box.innerHTML = '<span class="help">还没有热词</span>';
    return;
  }
  box.innerHTML = words
    .map(
      (word, index) =>
        `<span class="chip">${escapeHtml(word)}<b data-index="${index}" title="删除">×</b></span>`
    )
    .join("");
}

const expandedHistory = new Set();

function paintHistory() {
  const items = state.history || [];
  const box = $("historyList");
  if (!items.length) {
    expandedHistory.clear();
    box.innerHTML = '<div class="empty-state">还没有识别记录</div>';
    return;
  }
  const allPresets = allAiPresets();
  const defaultPreset = (state.config && state.config.ai && state.config.ai.preset) || "daily";
  box.innerHTML = items
    .map((item, index) => {
      const hasRaw = typeof item.raw_text === "string" && item.raw_text.length > 0;
      const presetLabel = presetLabelOf(item.ai_preset);
      const badge =
        item.source === "phone"
          ? `<span class="badge phone">${T("手机", "Phone")}</span>`
          : item.source === "pc-ai" || hasRaw
            ? `<span class="badge ai">${presetLabel ? `${T("AI 整理", "AI Polish")} · ${escapeHtml(presetLabel)}` : T("AI 整理", "AI Polish")}</span>`
            : `<span class="badge">${T("电脑", "PC")}</span>`;
      const seconds = ((item.ms || 0) / 1000).toFixed(1);
      const isOpen = expandedHistory.has(index);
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
                    <button class="ghost sm" data-retype-raw="${index}">${T("上屏原文", "Insert Raw")}</button>
                  </div>`
                : ""
            }
            <div class="hitem-repolish">
              <label>${T("整理风格", "Style")}</label>
              <select class="hitem-preset" data-preset-for="${index}">${presetOptions}</select>
              <button class="ghost sm" data-repolish="${index}">${hasRaw ? T("重新整理", "Re-Polish") : T("开始整理", "Polish")}</button>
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
            <button class="ghost sm" data-toggle-raw="${index}">${toggleText}</button>
            <button class="ghost sm" data-retype="${index}">${T("重新上屏", "Insert")}</button>
          </div>
        </div>
        ${detailHtml}
      </div>`;
    })
    .join("");
}

// ------------------------------------------------------------------ events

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
onInput("doubaoEndpoint", (v) => (state.config.asr.doubao.endpoint = v.trim()));
onInput("qwenKey", (v) => (state.config.asr.qwen.api_key = v.trim()));
onInput("qwenWorkspace", (v) => (state.config.asr.qwen.workspace = v.trim()));
onInput("qwenRegion", (v) => (state.config.asr.qwen.region = v.trim()));
onInput("qwenModel", (v) => (state.config.asr.qwen.model = v.trim()));
onInput("qwenLanguage", (v) => (state.config.asr.qwen.language = v.trim()));
onInput("qwenVad", (v) => (state.config.asr.qwen.vad_model = v.trim()));
onInput("qwenSilence", (v) => (state.config.asr.qwen.max_sentence_silence = Number(v) || 800));
onToggle("qwenKeepDialect", (v) => (state.config.asr.qwen.keep_dialect = v));
onInput("openaiBase", (v) => (state.config.asr.openai.base_url = v.trim()));
onInput("openaiKey", (v) => (state.config.asr.openai.api_key = v.trim()));
onInput("openaiModel", (v) => (state.config.asr.openai.model = v.trim()));
onInput("openaiLanguage", (v) => (state.config.asr.openai.language = v.trim()));

document.querySelectorAll("#providerChips button").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.config.asr.provider = btn.dataset.provider;
    paintAsr(state.config.asr);
    markDirty();
  });
});

document.querySelectorAll(".linkbtn").forEach((btn) => {
  btn.addEventListener("click", () => {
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
    btn.title = show ? "隐藏" : "显示明文";
    btn.setAttribute("aria-label", btn.title);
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
  $("clipboardRestoreValue").textContent = ms <= 0 ? "不恢复" : ms + " ms";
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
    state.config.output_mode = mode;
    paintOutputMode(mode);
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
    out.textContent = "输入一句话，这里显示最终会打出的文字";
    return;
  }
  try {
    const result = await invoke("preview_postprocess", {
      text: raw,
      punctuationToSpace: $("punctToSpace").checked,
      removeTrailingPeriod: $("removePeriod").checked,
    });
    out.classList.remove("empty");
    out.textContent = result === "" ? "（空字符串）" : result;
  } catch (error) {
    out.classList.add("empty");
    out.textContent = "预览失败：" + error;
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
async function stopMicTest(hintText) {
  micTesting = false;
  $("btnMicTest").textContent = "测试麦克风";
  $("micMeterFill").style.width = "0%";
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
    await stopMicTest("已停止测试");
    return;
  }
  micTesting = true;
  $("btnMicTest").textContent = "停止测试";
  $("micTestHint").textContent = "正在监听麦克风，请说话（30 秒后自动停止）…";
  $("micTestHint").className = "help";
  try {
    await invoke("start_mic_test", { device: $("micSelect").value || "" });
  } catch (error) {
    micTesting = false;
    $("btnMicTest").textContent = "测试麦克风";
    $("micMeterFill").style.width = "0%";
    $("micTestHint").textContent = String(error);
    $("micTestHint").className = "help error";
  }
});

api.event.listen("tapsay://mic-level", (event) => {
  const payload = event.payload || {};
  if (payload.error) {
    micTesting = false;
    $("btnMicTest").textContent = "测试麦克风";
    $("micMeterFill").style.width = "0%";
    $("micTestHint").textContent = "麦克风错误：" + payload.error;
    $("micTestHint").className = "help error";
    return;
  }
  if (payload.stopped) {
    micTesting = false;
    $("btnMicTest").textContent = "测试麦克风";
    $("micMeterFill").style.width = "0%";
    $("micTestHint").textContent = "测试已自动结束";
    $("micTestHint").className = "help";
    return;
  }
  if (!micTesting) return;
  const lv = Math.max(0, Math.min(1, Number(payload.level) || 0));
  const pct = Math.min(100, Math.round(Math.pow(lv, 0.55) * 100));
  $("micMeterFill").style.width = pct + "%";
});

$("btnTestAsr").addEventListener("click", async () => {
  const btn = $("btnTestAsr");
  const out = $("asrTestResult");
  btn.disabled = true;
  out.textContent = "正在连接当前识别服务…";
  out.className = "help";
  try {
    const res = await invoke("test_asr", { asr: state.config.asr });
    out.textContent = `连接与鉴权正常（${res.ms} ms）`;
    out.className = "help";
  } catch (error) {
    out.textContent = "测试失败：" + error;
    out.className = "help error";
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
  btn.textContent = "检查中…";
  status.hidden = false;
  status.className = "help";
  status.textContent = "正在连接 GitHub Releases…";
  link.hidden = true;
  try {
    const res = await invoke("check_update");
    if (res && res.has_update) {
      latestUpdateUrl = res.url || "https://github.com/vigilancez/TapSay/releases/latest";
      status.textContent = `发现新版本 ${res.tag}（当前 v${res.current}）`;
      link.textContent = "前往下载 →";
      link.hidden = false;
    } else {
      status.textContent = `当前已是最新版本（v${(res && res.current) || ""}）`;
    }
  } catch (error) {
    status.textContent = String(error);
    status.className = "help error";
  } finally {
    btn.disabled = false;
    btn.textContent = "检查更新";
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
onInput("historyLimit", (v) => (state.config.history_limit = Number(v) || 200));
$("historyRetention").addEventListener("change", () => {
  state.config.history_retention_days = Number($("historyRetention").value);
  markDirty();
});
onToggle("autostartToggle", (v) => (state.config.autostart = v));
onToggle("runAsAdminToggle", (v) => (state.config.run_as_admin = v));
onToggle("rdpCompatToggle", (v) => (state.config.rdp_hotkey_compat = v));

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
  if (activeBtn) activeBtn.textContent = v.trim() || "未命名风格";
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
      name: `自定义风格 ${n}`,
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
  $("btnHotkey").textContent = "修改";
  $("btnAiHotkey").textContent = "修改";
  try {
    const res = await invoke("finish_hotkey_capture", { vk, target });
    if (!res || res.cancelled) {
      toast("已取消修改", "ok");
      return;
    }
    if (target === "ai") {
      if (res.conflict) {
        toast("AI 触发键不能与主触发键相同", "err");
        return;
      }
      if (res.vk) {
        state.config.ai.hotkey_vk = res.vk;
        state.runtime.ai_hotkey_name = res.name;
        $("aiHotkeyName").textContent = res.name;
        toast("AI 触发键已改为 " + res.name, "ok");
      }
    } else if (res.vk) {
      state.config.hotkey_vk = res.vk;
      state.runtime.hotkey_name = res.name;
      $("hotkeyName").textContent = res.name;
      $("hotkeyState").textContent = "触发键 " + res.name;
      toast("触发键已改为 " + res.name, "ok");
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
  btn.textContent = "按下新键…";
  try {
    await invoke("begin_hotkey_capture", { target });
    window.addEventListener("keydown", onCaptureKeyDown, true);
  } catch (e) {
    activeCaptureTarget = null;
    btn.textContent = "修改";
    toast(String(e), "err");
  }
}

$("btnAiHotkey").addEventListener("click", () => startCapture("ai"));

$("btnTestAi").addEventListener("click", async () => {
  const btn = $("btnTestAi");
  const out = $("aiTestResult");
  btn.disabled = true;
  out.textContent = "正在请求模型测试…";
  out.className = "help";
  try {
    const res = await invoke("test_ai_polish", { ai: state.config.ai });
    out.textContent = `连通成功（${res.ms} ms）：${res.output}`;
    out.className = "help";
  } catch (error) {
    out.textContent = "测试失败：" + error;
    out.className = "help error";
  } finally {
    btn.disabled = false;
  }
});

$("btnHotkey").addEventListener("click", () => startCapture("primary"));

$("btnSave").addEventListener("click", save);

async function save() {
  if (saving) return;
  saving = true;
  $("btnSave").textContent = "保存中…";
  try {
    state = await invoke("save_config", { config: state.config });
    dirty = false;
    paint();
    toast("已保存", "ok");
  } catch (error) {
    toast(String(error), "err");
  } finally {
    saving = false;
    $("btnSave").textContent = dirty ? "保存 *" : "保存";
  }
}

$("btnClearHistory").addEventListener("click", async () => {
  state = await invoke("clear_history");
  paintHistory();
  toast("历史已清空", "ok");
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
    toast("请至少勾选一项要导出的数据", "err");
    return;
  }
  const btn = $("btnExportBackup");
  btn.disabled = true;
  try {
    const res = await invoke("export_backup", { options });
    if (res && !res.cancelled) {
      toast("备份已导出", "ok");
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
      ? `${p.exported_at}（v${p.app_version || "?"}）`
      : "—";
    const parts = [];
    if (p.has_settings) parts.push("应用设置");
    if (p.has_asr) parts.push("AI 服务与 API Key");
    if (p.has_hotwords) parts.push(`自定义热词（${p.hotwords_count} 条）`);
    if (p.has_history) parts.push(`识别历史（${p.history_count} 条，将合并去重）`);
    $("impModules").textContent = parts.join("、") || "无";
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
      $("btnSave").textContent = "保存";
      paint();
      applyTheme(state.runtime.theme);
      themeMode = state.config.theme === "light" ? "light" : "dark";
      renderThemeButton();
    }
    clearImportPreview();
    const parts = (res && res.parts ? res.parts : []).join("、");
    toast(parts ? `已导入：${parts}` : "导入完成", "ok");
  } catch (error) {
    toast(String(error), "err");
  } finally {
    btn.disabled = false;
  }
});

$("historyList").addEventListener("click", async (event) => {
  const btn = event.target.closest("button");
  if (!btn) return;

  if (btn.dataset.toggleRaw !== undefined) {
    const idx = Number(btn.dataset.toggleRaw);
    if (expandedHistory.has(idx)) {
      expandedHistory.delete(idx);
    } else {
      expandedHistory.add(idx);
    }
    paintHistory();
    return;
  }

  if (btn.dataset.retype !== undefined) {
    const item = state.history[Number(btn.dataset.retype)];
    if (!item) return;
    try {
      await invoke("retype", { text: item.text });
    } catch (error) {
      toast(String(error), "err");
    }
    return;
  }

  if (btn.dataset.retypeRaw !== undefined) {
    const item = state.history[Number(btn.dataset.retypeRaw)];
    if (!item || !item.raw_text) return;
    try {
      await invoke("retype", { text: item.raw_text });
    } catch (error) {
      toast(String(error), "err");
    }
    return;
  }

  if (btn.dataset.repolish !== undefined) {
    const idx = Number(btn.dataset.repolish);
    const select = $("historyList").querySelector(`select[data-preset-for="${idx}"]`);
    const preset = select ? select.value : "daily";
    const origLabel = btn.textContent;
    btn.disabled = true;
    btn.textContent = "整理中…";
    try {
      state = await invoke("polish_history_item", { index: idx, preset });
      expandedHistory.add(idx);
      paintHistory();
      toast("已按「" + (presetLabelOf(preset) || preset) + "」重新整理", "ok");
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
    $("btnResetPair").textContent = "再点一次确认重置";
    setTimeout(() => {
      resetArmed = false;
      $("btnResetPair").textContent = "重新生成配对密钥";
    }, 4000);
    return;
  }
  resetArmed = false;
  $("btnResetPair").textContent = "重新生成配对密钥";
  state = await invoke("reset_pairing");
  paint();
  toast("已重新生成，请用手机重新扫码", "ok");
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
  $("btnHotkey").textContent = "修改";
  if (payload.cancelled) {
    toast("已取消修改", "ok");
    return;
  }
  if (payload.vk) {
    state.config.hotkey_vk = payload.vk;
    state.runtime.hotkey_name = payload.name;
    $("hotkeyName").textContent = payload.name;
    $("hotkeyState").textContent = "触发键 " + payload.name;
    toast("触发键已改为 " + payload.name, "ok");
  }
});

api.event.listen("tapsay://ai-hotkey", (event) => {
  const payload = event.payload || {};
  $("btnAiHotkey").textContent = "修改";
  if (payload.cancelled) {
    toast("已取消修改", "ok");
    return;
  }
  if (payload.conflict) {
    toast("AI 触发键不能与主触发键相同", "err");
    return;
  }
  if (payload.vk) {
    state.config.ai.hotkey_vk = payload.vk;
    state.runtime.ai_hotkey_name = payload.name;
    $("aiHotkeyName").textContent = payload.name;
    toast("AI 触发键已改为 " + payload.name, "ok");
  }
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
    toast("读取配置失败：" + error, "err");
  } finally {
    requestAnimationFrame(() => invoke("show_settings").catch(() => {}));
  }
})();
