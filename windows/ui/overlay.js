// Overlay renderer. Show/hide is done by the Rust side; this only paints the current state
// and animates the level meter.
const api = window.__TAURI__;
const listen = (name, cb) => api && api.event.listen(name, cb);

const textEl = document.getElementById("text");
const hintEl = document.getElementById("hint");
const bars = Array.from(document.querySelectorAll("#bars span"));

let target = 0;
let shown = 0;
let active = false;

listen("tapsay://level", (event) => {
  // RMS of speech sits around 0.01–0.15; scale it into a usable bar height.
  target = Math.max(target, Math.min(1, (event.payload || 0) * 11));
});

listen("tapsay://overlay", (event) => {
  const state = event.payload || {};
  const phase = state.phase || "listening";
  active = phase === "listening";
  document.body.className = phase;
  textEl.textContent = state.text || "";
  hintEl.textContent = state.hint || "";
  if (!active) target = 0;
});

listen("tapsay://theme", (event) => {
  const resolved = event.payload === "light" ? "light" : "dark";
  document.documentElement.dataset.theme = resolved;
});

function frame() {
  shown += (target - shown) * 0.3;
  target *= 0.9;
  const time = performance.now() / 150;
  for (let i = 0; i < bars.length; i += 1) {
    const wobble = 0.7 + 0.3 * Math.sin(time + i * 0.85);
    const height = active ? Math.max(0.14, Math.min(1, shown * wobble)) : 0.16;
    bars[i].style.transform = `scaleY(${height.toFixed(3)})`;
  }
  requestAnimationFrame(frame);
}
frame();
