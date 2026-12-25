// The mini-screen panel. Shows the clock when nothing is being played and the network and hardware
// numbers when a game has focus. Every number comes from `panel_snapshot`, measured on this
// machine; a number that can't be read shows as a dash, never as a guess.
//
// The display has no touch, so nothing here waits for input: pages change by themselves, and a
// problem (the line going down, the GPU running hot) brings its own page to the front.
import { invoke } from "@tauri-apps/api/core";

interface Line {
  target: string;
  last_ms: number | null;
  avg_ms: number | null;
  jitter_ms: number | null;
  loss_pct: number;
  online: boolean;
  history: (number | null)[];
}
interface Gpu {
  temp_c: number;
  util_pct: number;
  vram_used_gb: number;
  vram_total_gb: number;
}
interface InGame {
  ms: number;
  jitter_ms: number | null;
  loss_pct: number;
  history: number[];
}
interface Snapshot {
  mode: "idle" | "game";
  game: string | null;
  league: boolean;
  focus: string | null;
  line: Line;
  cpu_pct: number;
  ram_used_gb: number;
  ram_total_gb: number;
  gpu: Gpu | null;
  down_mbps: number;
  up_mbps: number;
  ingame: InGame | null;
  /** The page a deck key is holding, or null while pages change by themselves. */
  hold: Page | null;
  age_ms: number;
}

type Page = "clock" | "net" | "sys";

/** Pages each mode moves through, with how long each stays up, in seconds. */
const ROTATION: Record<Snapshot["mode"], [Page, number][]> = {
  idle: [["clock", 40], ["sys", 10], ["net", 10]],
  game: [["net", 20], ["sys", 10]],
};
/** Numbers older than this are shown as stale. The sampler writes once a second. */
const STALE_MS = 5000;
/** GPU temperature that brings the hardware page forward. */
const GPU_HOT_C = 85;

const $ = <T extends Element = HTMLElement>(id: string): T => document.getElementById(id) as unknown as T;
const stage = $("stage");
const dots = $("dots");
const DASH = "–";

// ---------- layout ----------

/** Scales the 800x480 stage to fill the window, whatever the display's size or scaling. */
function fit(): void {
  const r = document.documentElement;
  stage.style.transform = `translate(-50%, -50%) scale(${Math.min(r.clientWidth / 800, r.clientHeight / 480)})`;
}
new ResizeObserver(fit).observe(document.documentElement);
fit();

// ---------- clock ----------

function tickClock(): void {
  const d = new Date();
  const h = d.getHours() % 12 || 12;
  const m = String(d.getMinutes()).padStart(2, "0");
  const html = `${h}:${m}<small>${d.getHours() < 12 ? "AM" : "PM"}</small>`;
  for (const id of ["clock", "time"]) {
    const el = $(id);
    if (el.innerHTML !== html) el.innerHTML = html;
  }
  // Re-armed on the second so the minute flips on time.
  setTimeout(tickClock, 1000 - (Date.now() % 1000) + 5);
}
tickClock();

function dateLine(): string {
  return new Date().toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });
}

// ---------- pages ----------

let mode: Snapshot["mode"] = "idle";
let step = 0;
let stepStarted = Date.now();
let shown: Page = "clock";

function show(page: Page, pages: Page[]): void {
  shown = page;
  stage.dataset.page = page;
  for (const p of ["clock", "net", "sys"] as Page[]) $(`page-${p}`).setAttribute("aria-hidden", String(p !== page));
  if (dots.childElementCount !== pages.length) dots.replaceChildren(...pages.map(() => document.createElement("i")));
  [...dots.children].forEach((d, i) => d.classList.toggle("on", pages[i] === page));
}

/** Picks the page to show now: a problem's page first, then one held from the deck, else the mode's rotation. */
function advance(snap: Snapshot | null): void {
  const next = snap?.mode ?? "idle";
  if (next !== mode) {
    mode = next;
    step = 0;
    stepStarted = Date.now();
  }
  const rotation = ROTATION[mode];
  if (Date.now() - stepStarted >= rotation[step][1] * 1000) {
    step = (step + 1) % rotation.length;
    stepStarted = Date.now();
  }
  const pages = rotation.map(([p]) => p);
  const pinned: Page | null = snap && !snap.line.online ? "net" : snap?.gpu && snap.gpu.temp_c >= GPU_HOT_C ? "sys" : null;
  show(pinned ?? snap?.hold ?? rotation[step][0], pages);
}

// ---------- rendering ----------

function text(id: string, value: string): void {
  const el = $(id);
  if (el.textContent !== value) el.textContent = value;
}

/** A value with a small grey unit after it. */
function unit(id: string, value: string, u: string): void {
  const el = $(id);
  const html = `${value}<small>${u}</small>`;
  if (el.innerHTML !== html) el.innerHTML = html;
}

const ms = (v: number | null | undefined): string => (v == null ? DASH : String(Math.round(v)));
const pct = (v: number): string => (v > 0 && v < 10 ? v.toFixed(1) : String(Math.round(v)));

/** The ping line. A lost echo breaks the line and leaves a grey tick on the baseline. */
function spark(history: (number | null)[]): void {
  const W = 740;
  const H = 96;
  const seen = history.filter((v): v is number => v != null);
  const top = Math.max(60, ...seen) * 1.1;
  const dx = W / Math.max(history.length - 1, 59);
  const x0 = W - (history.length - 1) * dx;
  let line = "";
  let lost = "";
  let pen = false;
  history.forEach((v, i) => {
    const x = (x0 + i * dx).toFixed(1);
    if (v == null) {
      lost += `M${x} ${H - 1}V${H - 12}`;
      pen = false;
      return;
    }
    line += `${pen ? "L" : "M"}${x} ${(H - 4 - (v / top) * (H - 10)).toFixed(1)}`;
    pen = true;
  });
  $("sparkLine").setAttribute("d", line);
  $("sparkLost").setAttribute("d", lost);
}

function bar(id: string, share: number, hot: boolean): void {
  const fill = $(id);
  fill.style.width = `${Math.max(0, Math.min(1, share)) * 100}%`;
  fill.parentElement?.classList.toggle("hot", hot);
}

function render(snap: Snapshot): void {
  const { line, gpu, ingame } = snap;
  const idle = snap.mode === "idle";

  // Header and footer: what the panel is reacting to.
  text("ctx", idle ? (shown === "clock" ? dateLine() : (snap.focus ?? "Desktop")) : (snap.game ?? "Game"));
  text("note", !line.online ? "No internet" : gpu && gpu.temp_c >= GPU_HOT_C ? "GPU hot" : snap.hold ? "Held" : "");

  // Clock page strip.
  if (line.online) unit("idlePing", ms(line.avg_ms), "ms");
  else text("idlePing", "Off");
  if (gpu) unit("idleGpu", String(gpu.temp_c), "°C");
  else text("idleGpu", DASH);
  unit("idleCpu", String(Math.round(snap.cpu_pct)), "%");
  unit("idleRam", snap.ram_used_gb.toFixed(1), "GB");

  // Network page. League writes its own in-game ping; for every other game the only honest
  // number is this line's ping to the internet, and the label says which one is on screen.
  const big = $("netMs").parentElement!;
  if (!line.online) {
    text("netLabel", `Internet · no reply from ${line.target}`);
    text("netMs", "OFFLINE");
    big.classList.add("word");
    $("netUnit").hidden = true;
  } else {
    big.classList.remove("word");
    $("netUnit").hidden = false;
    if (ingame) {
      text("netLabel", "In-game ping · from League");
      text("netMs", ms(ingame.ms));
    } else {
      text("netLabel", `Internet ping · ${line.target}`);
      text("netMs", ms(line.last_ms ?? line.avg_ms));
    }
  }
  if (ingame && line.online) {
    spark(ingame.history);
    unit("netLoss", pct(ingame.loss_pct), "%");
    unit("netJitter", ms(ingame.jitter_ms), "ms");
    text("netExtraLabel", "Internet");
    unit("netExtra", ms(line.avg_ms), "ms");
  } else {
    spark(line.history);
    unit("netLoss", pct(line.loss_pct), "%");
    unit("netJitter", ms(line.jitter_ms), "ms");
    text("netExtraLabel", "Down");
    unit("netExtra", snap.down_mbps >= 10 ? String(Math.round(snap.down_mbps)) : snap.down_mbps.toFixed(1), "Mb/s");
  }

  // Hardware page.
  $("gpuMeter").classList.toggle("off", !gpu);
  if (gpu) {
    // 30 °C is an idle card and 95 °C is the limit: the bar spans the range that matters.
    bar("gpuBar", (gpu.temp_c - 30) / 65, gpu.temp_c >= GPU_HOT_C);
    text("gpuText", `${gpu.temp_c}°C · ${gpu.util_pct}% load`);
    text("vram", `${gpu.vram_used_gb.toFixed(1)} / ${Math.round(gpu.vram_total_gb)} GB`);
  } else {
    text("gpuText", "No NVIDIA reading");
    text("vram", DASH);
  }
  bar("cpuBar", snap.cpu_pct / 100, snap.cpu_pct >= 90);
  text("cpuText", `${Math.round(snap.cpu_pct)}%`);
  text("ram", `${snap.ram_used_gb.toFixed(1)} / ${Math.round(snap.ram_total_gb)} GB`);
}

// ---------- polling ----------

let busy = false;
let last: Snapshot | null = null;

async function poll(): Promise<void> {
  if (busy) return;
  busy = true;
  try {
    const snap = await invoke<Snapshot>("panel_snapshot", { shown });
    // A sampler that has stopped writing leaves old numbers behind: treat them as no data.
    last = snap.age_ms <= STALE_MS ? snap : null;
  } catch {
    last = null;
  } finally {
    busy = false;
  }
  stage.classList.toggle("stale", !last);
  advance(last);
  if (last) render(last);
  else {
    text("ctx", shown === "clock" ? dateLine() : "Rig Doctor");
    text("note", "Waiting for data");
  }
}

show("clock", ROTATION.idle.map(([p]) => p));
text("ctx", dateLine());
void poll();
setInterval(() => void poll(), 1000);
