// The mini-screen panel. Shows the clock when nothing is being played and the network and hardware
// numbers when a game has focus. Every number comes from `panel_snapshot`, measured on this
// machine; a number that can't be read shows as a dash, never as a guess.
//
// The display has no touch, so nothing here waits for input: each scene (a raid, the desktop,
// nobody there) has one page that stays up, the deck's keys bring up the others, and only the line
// going down or a game crashing takes the screen by itself.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { type Chat, renderChat } from "./chat";
import { type Coach, coachHas, renderCoach } from "./coach";
import { floorAt, floorName, floorPicture, heading, icon, large, photo, place, shape } from "./tarkov-map";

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
interface Piece {
  id: string;
  name: string;
  count: number;
}
interface Kit {
  name: string;
  role: string;
  how: string;
  cost: number | null;
  maps: string[];
  gun: { id: string; name: string; picture: string | null };
  ammo: Piece;
  gear: Piece[];
  /** The active quests its gun counts for on the map. */
  quests: string[];
}
/** A gun a quest wants built (src-tauri/src/loadout.rs). */
interface Build {
  quest: string;
  gun: string;
  picture: string;
  active: boolean;
  level: number;
  specs: [string, string][];
  parts: Piece[];
  /** Kinds of part where any one will do. */
  any: string[];
}
interface Tarkov {
  raid: { map: string; minutes: number | null; server: string | null; scav: boolean; since: string | null } | null;
  last: { map: string; server: string | null; ping: number } | null;
  /** Null until the public quest data has been read. */
  needs: {
    quests: { name: string }[];
    goals: { quest: string; text: string; count: number; maps: string[]; spots: { map: string; x: number; z: number }[] }[];
    items: { name: string; count: number; found_in_raid: boolean; quest: string; ids: string[] }[];
    /** The raids that would move the quests the most, the next one first (src-tauri/src/advisor.rs). */
    plan: { map: string; quests: number; finishes: number; leads_to: number; todo: { quest: string; text: string; count: number }[]; bring: string[] }[];
    exits: Record<string, { name: string; who: string; x: number; z: number }[]>;
  } | null;
  news: {
    sold: { id: string; name: string; count: number; paid: string }[];
    insurance: { map: string; items: number; until: number }[];
  };
  history: {
    raids: number;
    scav: number;
    seconds: number;
    queue: number | null;
    servers: { name: string; ping: number; raids: number }[];
    last: { map: string; server: string; scav: boolean; at: string; seconds: number | null; ping: number | null }[];
  };
  /** What the deck's keys have picked. Floor and zoom only count up, and wrap here. */
  view: { map: string | null; quest: string | null; floor: number; zoom: number; quests: boolean; kit: string | null };
  /** The player's kits, and the one to take on the map being played, or the one to play next. */
  kits: { map: string | null; pick: number; all: Kit[] };
  /** The ways out of the raid that is on. One the public data lacks has no place. */
  ways: { name: string; who: string; x: number | null; z: number | null; closed: boolean; needs: string | null }[];
  /** Whether they are the game's own list, and not every one there could be. */
  listed: boolean;
  /** Where the player has been in it, by their screenshots, the newest last (src-tauri/src/position.rs). */
  trail: { x: number; y: number; z: number; turn: number }[];
}
interface Chart {
  title: string;
  note: string;
  kind: "bars" | "columns" | "line";
  unit: string;
  rows: string;
  points: { label: string; value: number; n: number }[];
}
interface Crash {
  game: string;
  at: string;
  cause: "memory" | "driver" | "froze" | "crashed";
  module: string | null;
  times: number;
  memory: { used_gb: number; limit_gb: number; top: [string, number][] } | null;
  gpu_c: number | null;
  pinned: boolean;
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
  /** Memory programs have asked for, against RAM and page file together. */
  commit_gb: number;
  commit_limit_gb: number;
  gpu: Gpu | null;
  down_mbps: number;
  up_mbps: number;
  ingame: InGame | null;
  /** Set while Escape from Tarkov runs. */
  tarkov: Tarkov | null;
  /** Set while League runs and Voxren's companion answers. */
  coach: Coach | null;
  chat: Chat;
  crash: Crash | null;
  /** When, the GPU's watts and the CPU's, oldest first. Only while the power page is up. */
  /** The chart Claude picked. Its numbers were worked out by the app (src-tauri/src/visual.rs). */
  visual: { busy: boolean; chart: Chart | null; error: string | null };
  power: [number, number | null, number | null][] | null;
  /** The guns to build, only while their page is up. Kept for when the game is closed. */
  gunsmith: { all: Build[]; at: number } | null;
  /** The page a deck key is holding, or null while the scene picks it. */
  hold: Page | null;
  /** What is going on: see `Scene` in src-tauri/src/panel.rs. The deck goes by it too. */
  scene: "desk" | "game" | "raid" | "lobby" | "away" | "afk";
  age_ms: number;
}

type Page = "kits" | "gunsmith" | "clock" | "net" | "sys" | "raid" | "quests" | "items" | "map" | "quest" | "history" | "crash" | "power" | "visual" | "call" | "plan" | "matchup" | "chat";
const TARKOV_PAGES: Page[] = ["raid", "quests", "items", "kits", "map", "quest", "history"];
const COACH_PAGES: Page[] = ["call", "plan", "matchup"];
const PAGES: Page[] = ["clock", "net", "sys", "crash", "power", "visual", "chat", "gunsmith", ...COACH_PAGES, ...TARKOV_PAGES];

/** The one page each scene shows. It stays until the scene changes or a deck key asks for another. */
const HOME: Record<Snapshot["scene"], Page> = { desk: "clock", away: "clock", afk: "clock", game: "net", raid: "map", lobby: "quests" };
/** Numbers older than this are shown as stale. The sampler writes once a second. */
const STALE_MS = 5000;
/** GPU temperature that is called hot. The deck draws the same line (src-tauri/src/deck.rs). */
const GPU_HOT_C = 85;
/** How long a crash stays up by itself. */
const CRASH_MS = 180_000;
/** Rows of a long list that fit at once, and how long each set of them stays up, in seconds. */
const ROWS = 3;
const ROWS_S = 12;
/** How long each gun to build stays up while the game is closed and no key steps through them. */
const BUILD_S = 30;

const $ = <T extends Element = HTMLElement>(id: string): T => document.getElementById(id) as unknown as T;
const stage = $("stage");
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

let shown: Page = "clock";

function show(page: Page): void {
  shown = page;
  stage.dataset.page = page;
  for (const p of PAGES) $(`page-${p}`).setAttribute("aria-hidden", String(p !== page));
}

/** Picks the page to show now: a crash, nobody there, the line down, one held from the deck, else the scene's own. */
function pick(snap: Snapshot): Page {
  if (snap.crash?.pinned && Date.now() - Date.parse(snap.crash.at) < CRASH_MS) return "crash";
  if (snap.scene === "afk") return "clock";
  if (!snap.line.online) return "net";
  // Tarkov can close while a deck key holds one of its pages.
  // So can League, or the coach may have nothing on that page now.
  if (snap.hold && (snap.tarkov || !TARKOV_PAGES.includes(snap.hold)) && (!COACH_PAGES.includes(snap.hold) || coachHas(snap.coach, snap.hold))) return snap.hold;
  if (snap.scene === "game" && snap.league && snap.coach?.home) return snap.coach.home;
  const home = HOME[snap.scene];
  return home === "map" && !shape(snap.tarkov?.raid?.map ?? "") ? "raid" : home;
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

// ---------- Tarkov ----------

interface Row {
  lead?: string;
  /** Items to show pictures of. */
  ids?: string[];
  text: string;
  under: string;
}

/** An item's icon, or its larger picture. It takes up no room when it can't be fetched. */
function itemPicture(id: string, from = icon): HTMLImageElement {
  const img = document.createElement("img");
  img.alt = "";
  from(id).then(
    (url) => (img.src = url),
    () => img.remove(),
  );
  return img;
}

/** Shows a list a few rows at a time, starting from the top each time its page comes up. */
const lists: Partial<Record<Page, { from: number; html: string }>> = {};
function rows(page: Page, title: string, all: Row[], empty: string): void {
  const list = (lists[page] ??= { from: Date.now(), html: "" });
  if (shown !== page) list.from = Date.now();
  const sets = Math.max(1, Math.ceil(all.length / ROWS));
  const set = Math.floor((Date.now() - list.from) / 1000 / ROWS_S) % sets;
  text(page === "quest" ? "questName" : `${page}Label`, sets > 1 ? `${title} · ${set + 1}/${sets}` : title);
  const now: Row[] = all.length ? all.slice(set * ROWS, (set + 1) * ROWS) : [{ text: empty, under: "" }];
  const key = JSON.stringify(now);
  if (key === list.html) return;
  list.html = key;
  const el = (tag: string, words: string, cls = ""): HTMLElement => Object.assign(document.createElement(tag), { textContent: words, className: cls });
  $(`${page}List`).replaceChildren(
    ...now.map((r) => {
      const li = document.createElement("li");
      const box = document.createElement("div");
      box.append(el("p", r.text), el("span", r.under, "label"));
      if (r.lead) li.append(el("b", r.lead));
      if (r.ids?.length) {
        const icons = el("div", "", "icons");
        icons.append(...r.ids.map((id) => itemPicture(id)));
        li.append(icons);
      }
      li.append(box);
      return li;
    }),
  );
}

// ---------- kits and builds ----------

const make = (tag: string, words = "", cls = ""): HTMLElement => Object.assign(document.createElement(tag), { textContent: words, className: cls });
/** An icon and what it is, with how many when that is more than one. */
function piece({ id, name, count }: Piece): HTMLElement {
  const li = make("li");
  li.append(itemPicture(id), make("span", count > 1 ? `${count}× ${name}` : name));
  return li;
}

const KIT_ROWS = 5;
/** As many pieces of gear as have room. */
const GEAR = 12;
let drawnKits = "";

/** The player's kits, with the one to take in white and the one being looked at beside them. */
function renderKits({ kits, view }: Tarkov): void {
  const { all, pick, map } = kits;
  const key = JSON.stringify([kits, view.kit]);
  if (key === drawnKits) return;
  drawnKits = key;
  $("kitsNone").hidden = all.length > 0;
  $("kitsBody").hidden = !all.length;
  if (!all.length) return;
  const picked = all.findIndex((k) => k.name === view.kit);
  const at = picked < 0 ? pick : picked;
  const from = Math.max(0, Math.min(at - 2, all.length - KIT_ROWS));
  $("kitsList").replaceChildren(
    ...all.slice(from, from + KIT_ROWS).map((k, i) => {
      const li = make("li", "", `${from + i === pick ? "take" : ""} ${from + i === at ? "at" : ""}`);
      li.append(make("b", k.name), make("span", k.gun.name));
      return li;
    }),
  );
  const kit = all[at];
  // Why it is the one to take, or what it is for.
  const why = at !== pick ? (kit.maps.length ? `For ${kit.maps.join(", ")}` : kit.role) : !map ? "Take this" : kit.quests.length || kit.maps.includes(map) ? `Take this on ${map}` : `Take this · ${kit.role}`;
  text("kitWhy", why);
  text("kitGun", kit.gun.name);
  text("kitAmmo", `${kit.ammo.count}× ${kit.ammo.name}`);
  text("kitCost", kit.cost ? `about ${Math.round(kit.cost / 1000)}k ₽` : "");
  text("kitHow", kit.how);
  text("kitQuests", kit.quests.length ? `Counts for ${kit.quests.join(", ")}` : "");
  $("kitPicture").replaceChildren(itemPicture(kit.gun.picture ?? kit.gun.id, large));
  $("kitGear").replaceChildren(...kit.gear.slice(0, GEAR).map(piece));
}

let drawnBuild = "";
let buildsFrom = Date.now();

/** One gun a quest wants built: the numbers it has to reach and the parts it must have. */
function renderGunsmith({ all, at }: NonNullable<Snapshot["gunsmith"]>, playing: boolean): void {
  if (shown !== "gunsmith") buildsFrom = Date.now();
  // With the game closed no key steps through them, so they take turns: the ones to build now, or all.
  const now = all.some((b) => b.active) ? all.flatMap((b, i) => (b.active ? [i] : [])) : all.map((_, i) => i);
  const turn = Math.floor((Date.now() - buildsFrom) / 1000 / BUILD_S);
  const n = playing ? at : now[(Math.max(0, now.indexOf(at)) + turn) % now.length];
  const b = all[n];
  const key = JSON.stringify([b, n, all.length]);
  if (key === drawnBuild) return;
  drawnBuild = key;
  $("gunsmithNone").hidden = !!b;
  $("gunsmithBody").hidden = !b;
  if (!b) return;
  text("buildState", [b.active ? "Build now" : b.level ? `From level ${b.level}` : "Later", `${n + 1}/${all.length}`].join(" · "));
  text("buildGun", b.gun);
  text("buildQuest", b.quest);
  $("buildPicture").replaceChildren(itemPicture(b.picture, large));
  $("buildSpecs").replaceChildren(
    ...b.specs.map(([name, value]) => {
      const cell = make("div");
      cell.append(make("span", name), make("b", value));
      return cell;
    }),
  );
  $("buildParts").replaceChildren(...b.parts.map(piece), ...b.any.map((a) => make("li", a, "any")));
  const rows = b.parts.length + b.any.length;
  $("buildParts").className = `pieces${rows <= 4 ? " few" : ""}${rows <= 2 ? " two" : ""}`;
  $("buildSpecs").classList.toggle("many", b.specs.length > 6);
  // What comes after it, where there is room to say so.
  const then = [...all.slice(n + 1), ...all.slice(0, n)].filter((o) => o.active === b.active).slice(0, 4);
  text("buildNext", rows <= 3 && then.length ? `${b.active ? "Also now" : "After it"}: ${then.map((o) => o.gun).join(", ")}` : "");
}

// ---------- the map ----------

const MAP_BOX = [600, 480];
/** How close a close-up is. */
const CLOSE = 3;
const SIDE_ROWS = 4;
let drawnMap = "";
let drawnMarks = "";
let sideFrom = { of: "", at: 0 };

/** Puts each exit's name beside its square: the first side where it fits on the map and covers no
 *  other name, square or goal. One that fits nowhere goes where it covers least. */
type Box = [number, number, number, number];
function setNames(ways: { name: HTMLElement; x: number; y: number }[], goals: Box[]): void {
  const [bw, bh] = MAP_BOX;
  const seen = ways.filter((e) => e.x > 0 && e.y > 0 && e.x < bw && e.y < bh);
  const taken: Box[] = [...goals, ...seen.map((e): Box => [e.x - 8, e.y - 8, e.x + 8, e.y + 8])];
  for (const e of seen) {
    const [w, h] = [e.name.offsetWidth, e.name.offsetHeight];
    // Names slide along the edge rather than run off it.
    const fit = ([l, t]: [number, number]): [number, number] => [Math.max(3, Math.min(bw - w - 3, l)), Math.max(3, Math.min(bh - h - 3, t))];
    // Closest first: under and over the square, then beside it, then a little farther away.
    const sides = [10, 26].flatMap((d): [number, number][] => [
      ...[-w / 2, -8, 8 - w].flatMap((x): [number, number][] => [[e.x + x, e.y + d], [e.x + x, e.y - h - d]]),
      ...[-h / 2, 0, -h].flatMap((y): [number, number][] => [[e.x + d + 2, e.y + y], [e.x - w - d - 2, e.y + y]]),
    ]);
    const free = ([l, t]: [number, number]): boolean => taken.every(([tl, tt, tr, tb]) => l >= tr + 2 || l + w <= tl - 2 || t >= tb || t + h <= tt);
    const at = sides.map(fit).find(free);
    // With no room, only the square: the list beside the map or a closer look names it.
    e.name.hidden = !at;
    if (!at) continue;
    const [l, t] = at;
    taken.push([l, t, l + w, t + h]);
    // Measured from the square's own corner.
    Object.assign(e.name.style, { left: `${l - e.x + e.name.parentElement!.clientWidth / 2}px`, top: `${t - e.y + e.name.parentElement!.clientHeight / 2}px` });
  }
}

function renderMap({ raid, needs, view, ways: open, listed, trail }: Tarkov): void {
  const map = view.map ?? raid?.map ?? "";
  const ratio = shape(map);
  const goals = needs?.goals.filter((g) => g.maps.includes(map)) ?? [];
  const quest = goals.some((g) => g.quest === view.quest) ? view.quest : null;
  // Where the player is, on the map of the raid that is on. The floors start from theirs.
  const been = ratio && raid?.map === map ? trail : [];
  const you = been.at(-1);
  const yours = you ? floorAt(map, you.x, you.y, you.z) : 0;
  const level = yours + view.floor;
  const floor = ratio ? floorName(map, level) : "";
  text("mapName", floor ? `${map} · ${floor}` : map);
  text("mapTime", raid ? raidClock(raid).time : "");

  // In a raid, its own ways out. Any other map has every one, for either side.
  const mine = raid?.map === map && open.length > 0;
  const all = mine ? open : (needs?.exits[map] ?? []);
  const exits = all
    .flatMap((e) => (e.x == null || e.z == null ? [] : [{ ...e, x: e.x, z: e.z }]))
    // A gate for both sides is listed for each. The PMC's is the one to draw.
    .filter((e, i, all) => !all.some((o, j) => o.name === e.name && Math.hypot(o.x - e.x, o.z - e.z) < 30 && (o.who === e.who ? j < i : e.who === "scav")))
    // The data has a few that are nowhere near the map.
    .filter((e) => ratio && place(map, e.x, e.z).every((v) => v > -0.05 && v < 1.05));

  // What the numbers stand for: one quest's goals once one is picked, else the quests.
  const names = quest ? [] : [...new Set(goals.map((g) => g.quest))];
  const numbered = !view.quests
    ? []
    : quest
      ? goals.filter((g) => g.quest === quest).map((g) => ({ words: g.count > 1 ? `${g.count}× ${g.text}` : g.text, spots: g.spots }))
      : names.map((n) => ({ words: n, spots: goals.filter((g) => g.quest === n).flatMap((g) => g.spots) }));
  const marks = numbered.map((n) => n.spots.filter((s) => s.map === map));

  const of = `${map}/${quest}`;
  if (shown !== "map" || sideFrom.of !== of) sideFrom = { of, at: Date.now() };
  const sets = Math.max(1, Math.ceil(numbered.length / SIDE_ROWS));

  // The Zoom key goes from the whole map to a close-up of each mark in turn, then back.
  const spots = marks.flatMap((all, i) => all.map((s) => ({ ...s, i })));
  const stops = view.quests ? spots : exits;
  const zoomed = view.zoom % (Math.max(1, stops.length) + 1);
  const at = zoomed ? stops[zoomed - 1] : undefined;
  const goal = view.quests && zoomed ? spots[zoomed - 1] : undefined;
  const zoom = zoomed ? CLOSE : 1;
  const set = goal ? Math.floor(goal.i / SIDE_ROWS) : Math.floor((Date.now() - sideFrom.at) / 1000 / ROWS_S) % sets;
  const from = set * SIDE_ROWS;
  const key = JSON.stringify([map, floor, quest, zoomed, from, raid?.map === map && [open, listed], numbered, !!needs, view.quests, been]);
  if (key === drawnMarks) return;
  drawnMarks = key;

  const lost = all.filter((e) => e.x == null).map((e) => e.name);
  if (view.quests) {
    text("mapTitle", quest ?? (goals.length ? "Quests here" : "No quest goals here"));
    text("mapWays", "");
  } else {
    text("mapTitle", !mine ? "Extracts" : `${listed ? "Your" : "Possible"} ${raid.scav ? "Scav " : ""}extracts`);
    text("mapWays", !mine ? "■ PMC  □ Scav  ○ Transit" : !listed ? "To see only yours: O twice, then hold Zoom." : lost.length ? `Not on the map: ${lost.join(", ")}` : "");
  }
  // The game's list in its own order, or until it is read, the Scav exits the logs say a PMC was given.
  const rows = view.quests || !mine ? [] : open.filter((e) => e.who !== "transit" && (listed || (e.who === "scav" && !raid.scav)));
  const transits = listed && mine && !view.quests ? open.filter((e) => e.who === "transit").map((e) => e.name.replace(/^Transit to /, "")) : [];

  $("mapWays").hidden = !$("mapWays").textContent;
  $("mapGoals").classList.toggle("ways", rows.length > 0);
  $("mapGoals").replaceChildren(
    ...rows.map((e) => {
      const li = document.createElement("li");
      li.textContent = e.name.replace(" (Flare)", "");
      li.classList.toggle("closed", e.closed);
      // A line under it: that it is closed, or what it asks for.
      const under = e.closed ? "Closed, UN hostile" : [e.who === "scav" && !raid?.scav ? "Your Scav extract" : "", e.needs].filter(Boolean).join(", ");
      if (under) li.append(Object.assign(document.createElement("small"), { textContent: under }));
      return li;
    }),
    ...(transits.length ? [Object.assign(document.createElement("li"), { className: "transits", textContent: `Transits: ${transits.join(", ")}` })] : []),
    ...numbered.slice(from, from + SIDE_ROWS).map((n, i) => {
      const li = document.createElement("li");
      const b = document.createElement("b");
      const span = document.createElement("span");
      b.textContent = String(from + i + 1);
      // Nowhere to point to: the data gives no place for it.
      b.classList.toggle("none", !marks[from + i].length);
      span.textContent = n.words;
      li.append(b, span);
      li.classList.toggle("at", goal?.i === from + i);
      return li;
    }),
  );

  const sheet = $("mapSheet");
  const image = $<HTMLImageElement>("mapImage");
  sheet.hidden = !ratio;
  text("mapNote", ratio ? "" : map ? "No map of this place" : "No map picked");
  if (!ratio) return;
  const [bw, bh] = MAP_BOX;
  const w = Math.min(bw, bh * ratio) * zoom;
  const h = w / ratio;
  // Closer in, the mark is in the middle, as far as the map's edges allow.
  const [mx, my] = at ? place(map, at.x, at.z) : [0.5, 0.5];
  const edge = (box: number, size: number, m: number): number => (size <= box ? (box - size) / 2 : Math.max(box - size, Math.min(0, box / 2 - m * size)));
  const [left, top] = [edge(bw, w, mx), edge(bh, h, my)];
  Object.assign(sheet.style, { width: `${w}px`, height: `${h}px`, left: `${left}px`, top: `${top}px` });

  const put = (cls: string, x: number, z: number, words: string): HTMLElement => {
    const el = document.createElement("div");
    const [u, v] = place(map, x, z);
    el.className = `mark ${cls}`;
    Object.assign(el.style, { left: `${u * 100}%`, top: `${v * 100}%` });
    el.textContent = words;
    return el;
  };
  const ways = exits.map((e) => {
    // A Scav's exit is only marked as one where the other kind is there too.
    const el = put(`exit ${e.who === "scav" && raid?.scav && mine ? "" : e.who}${"closed" in e && e.closed ? " closed" : ""}`, e.x, e.z, "");
    const name = Object.assign(document.createElement("span"), { textContent: e.name.replace(/^Transit to /, "To ") });
    // Under the quests a way out is only a mark.
    if (!view.quests) el.append(name);
    const [u, v] = place(map, e.x, e.z);
    const at = { x: left + u * w, y: top + v * h };
    if (!zoomed) {
      // One just past the edge of the drawing is shown on the edge.
      at.x = Math.max(8, Math.min(bw - 8, at.x));
      at.y = Math.max(8, Math.min(bh - 8, at.y));
      Object.assign(el.style, { left: `${at.x - left}px`, top: `${at.y - top}px` });
    }
    return { el, name, who: e.who, ...at };
  });
  const me = you ? [put(floorName(map, yours) === floor ? "you" : "you off", you.x, you.z, "")] : [];
  if (you) me[0].style.transform = `translate(-50%, -50%) rotate(${heading(map, you.turn)}deg)`;
  $("mapMarks").replaceChildren(
    ...(been.length > 1 ? [route(been.map((p) => place(map, p.x, p.z)))] : []),
    ...ways.map((e) => e.el),
    ...spots.map((s) => put(s === goal ? "goal at" : "goal", s.x, s.z, String(s.i + 1))),
    ...me,
  );

  // The PMC's own names get their place first.
  const rank = ["pmc", "shared", "scav", "transit"];
  if (!view.quests) setNames(
    ways.sort((a, b) => rank.indexOf(a.who) - rank.indexOf(b.who)),
    [...spots, ...(you ? [you] : [])].map((s): Box => {
      const [u, v] = place(map, s.x, s.z);
      const [x, y] = [left + u * w, top + v * h];
      return [x - 12, y - 12, x + 12, y + 12];
    }),
  );

  const want = `${map}/${floor}`;
  if (want === drawnMap) return;
  drawnMap = want;
  image.removeAttribute("src");
  image.classList.toggle("photo", photo(map));
  floorPicture(map, level).then(
    (url) => {
      if (drawnMap === want) image.src = url;
    },
    () => {
      if (drawnMap !== want) return;
      text("mapNote", "Could not fetch the map");
      // Tried again the next time something on the page changes.
      drawnMap = "";
      drawnMarks = "";
    },
  );
}

/** The way walked, as a line over the whole picture. */
function route(points: [number, number][]): SVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const line = document.createElementNS("http://www.w3.org/2000/svg", "polyline");
  svg.setAttribute("viewBox", "0 0 1 1");
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("class", "route");
  line.setAttribute("points", points.map((p) => p.join(",")).join(" "));
  svg.append(line);
  return svg;
}

/** The raid's clock: the time left, or for a Scav, who joins one already running, the time since. */
function raidClock(raid: NonNullable<Tarkov["raid"]>): { label: string; time: string } {
  if (!raid.since) return { label: "Loading", time: DASH };
  const gone = Math.max(0, (Date.now() - new Date(raid.since).getTime()) / 1000);
  if (raid.scav || !raid.minutes) return { label: "Time in raid", time: minutes(gone) };
  return { label: "Time left", time: minutes(Math.max(0, raid.minutes * 60 - gone)) };
}

const minutes = (s: number): string => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

/** Fills a table, only when something in it changed. */
const tables: Record<string, string> = {};
function table(id: string, all: [string, string][][]): void {
  const key = JSON.stringify(all);
  if (tables[id] === key) return;
  tables[id] = key;
  $(id).replaceChildren(
    ...all.map((cells) => {
      const tr = document.createElement("tr");
      tr.append(...cells.map(([words, cls]) => Object.assign(document.createElement("td"), { textContent: words, className: cls })));
      return tr;
    }),
  );
}

function renderHistory(h: Tarkov["history"]): void {
  text("histRaids", String(h.raids));
  text("histScav", h.raids ? `${Math.round((h.scav / h.raids) * 100)}%` : DASH);
  unit("histTime", String(Math.round(h.seconds / 3600)), "h");
  if (h.queue == null) text("histQueue", DASH);
  else unit("histQueue", h.queue < 90 ? String(Math.round(h.queue)) : (h.queue / 60).toFixed(1), h.queue < 90 ? "s" : "min");
  table("histServers", h.servers.map((s) => [[s.name, ""], [`${Math.round(s.ping)} ms`, "n"], [`${s.raids} raids`, "dim"]]));
  table(
    "histLast",
    h.last.map((r) => [
      [r.scav ? `${r.map} (Scav)` : r.map, ""],
      [r.seconds == null ? DASH : minutes(r.seconds), "n"],
      [r.server, "dim"],
    ]),
  );
}

/** What sold and what insurance sent back, for the top of the items page. */
function newsRows({ sold, insurance }: Tarkov["news"]): Row[] {
  const left = (until: number): string => {
    const hours = Math.max(0, until - Date.now() / 1000) / 3600;
    return hours >= 48 ? `${Math.floor(hours / 24)} days left` : `${Math.floor(hours)} h left`;
  };
  return [
    ...insurance.map((i) => ({ lead: `${i.items}×`, text: "Insurance to collect", under: [i.map, left(i.until)].filter(Boolean).join(" · ") })),
    ...sold.map((s) => ({ lead: `${s.count}×`, ids: [s.id], text: s.name, under: `Sold · ${s.paid}` })),
  ];
}

const TODO_ROWS = 3;

/** Between raids: the raid to play next and why, and what to take, keep and do after it. */
function renderAdvice(needs: NonNullable<Tarkov["needs"]>, kits: Tarkov["kits"]): void {
  const [next, ...then] = needs.plan;
  if (!next) return;
  const n = (count: number, what: string): string => `${count} ${what}${count === 1 ? "" : "s"}`;
  text("adviceMap", next.map);
  text("adviceWhy", [next.quests > TODO_ROWS ? `Top ${TODO_ROWS} of ${next.quests} quests` : n(next.quests, "quest"), next.finishes ? `could finish ${next.finishes}` : "", next.leads_to ? `leads to ${next.leads_to} more` : ""].filter(Boolean).join(" · "));
  const el = (tag: string, words: string, cls = ""): HTMLElement => Object.assign(document.createElement(tag), { textContent: words, className: cls });
  // One row for each quest, with everything it wants on this map. The heading names the map already.
  const quests = new Map<string, string[]>();
  for (const t of next.todo) {
    const words = t.text.replace(` on ${next.map}`, "");
    quests.set(t.quest, [...(quests.get(t.quest) ?? []), t.count > 1 ? `${t.count}× ${words}` : words]);
  }
  $("adviceTodo").replaceChildren(
    ...[...quests].slice(0, TODO_ROWS).map(([quest, todo]) => {
      const li = document.createElement("li");
      li.append(el("b", quest), el("span", todo.join("; ")));
      return li;
    }),
  );
  const part = (title: string, all: string[], most: number): HTMLElement[] =>
    all.length ? [el("div", title, "label"), ...all.slice(0, most).map((a, i) => el("p", i === most - 1 && all.length > most ? `and ${all.length - i} more` : a))] : [];
  // The same thing wanted by two quests is one line.
  const keep = new Map<string, number>();
  for (const i of needs.items) {
    if (!i.found_in_raid) continue;
    // Said short: "medicine" for "Any medicine items", and the first of several kinds.
    const [first, ...others] = i.name.replace(/^Any (.*) items$/, "$1").split(" / ");
    const name = others.length ? `${first} or similar` : first;
    keep.set(name, (keep.get(name) ?? 0) + i.count);
  }
  const kit = kits.all[kits.pick];
  $("adviceSide").replaceChildren(...part("Kit", kit ? [`${kit.name}: ${kit.gun.name}`] : [], 1), ...part("Bring", next.bring, 3), ...part("Keep if found", [...keep].map(([name, count]) => `${count}× ${name}`), kit ? 3 : 4), ...part("Then", then.map((s) => `${s.map} (${s.quests})`), 2));
}

function renderTarkov(t: Tarkov, snap: Snapshot): void {
  const { raid, last, needs, view } = t;
  renderMap(t);
  renderHistory(t.history);
  renderKits(t);
  if (raid) {
    const { label, time } = raidClock(raid);
    text("raidLabel", label);
    text("raidTime", time);
  } else {
    text("raidLabel", last ? `Last raid · ${last.map} · average ping` : "No raid");
    if (last) unit("raidTime", ms(last.ping), "ms");
    else text("raidTime", DASH);
  }
  text("raidServer", (raid ? (raid.server ?? "This PC") : last?.server) ?? DASH);
  if (snap.line.online) unit("raidPing", ms(snap.line.avg_ms), "ms");
  else text("raidPing", "Off");
  if (snap.gpu) unit("raidGpu", String(snap.gpu.temp_c), "°C");
  else text("raidGpu", DASH);
  unit("raidCpu", String(Math.round(snap.cpu_pct)), "%");

  if (!needs) {
    for (const p of ["quests", "items", "quest"] as Page[]) rows(p, p, [], "Waiting for quest data");
    return;
  }
  const { goals, items } = needs;
  const advise = !raid && needs.plan.length > 0;
  $("advice").hidden = !advise;
  $("questsLabel").hidden = $("questsList").hidden = advise;
  if (advise) renderAdvice(needs, t.kits);
  if (raid) {
    const here = goals.filter((g) => g.maps.includes(raid.map));
    const anywhere = goals.filter((g) => !g.maps.length);
    const row = (g: (typeof goals)[number], where = ""): Row => ({ lead: g.count > 1 ? `${g.count}×` : undefined, text: g.text, under: g.quest + where });
    rows("quests", `To do on ${raid.map}`, [...here.map((g) => row(g)), ...anywhere.map((g) => row(g, " · any map"))], "No quest goals on this map");
  } else {
    // Nothing to plan a raid around: the quests by name.
    rows("quests", "Quests", needs.quests.map((q) => ({ text: q.name, under: "Any map" })), "No active quests in the logs");
  }
  const item = (i: (typeof items)[number], under: string): Row => ({ lead: `${i.count}×`, ids: i.ids, text: i.name, under: [i.found_in_raid ? "Found in raid" : "", under].filter(Boolean).join(" · ") });
  const news = newsRows(t.news);
  rows("items", news.length ? "New, then looking for" : "Looking for", [...news, ...items.map((i) => item(i, i.quest))], "No items needed");

  const quest = view.quest ?? needs.quests[0]?.name;
  rows(
    "quest",
    quest ?? "Quests",
    [
      ...goals.filter((g) => g.quest === quest).map((g) => ({ lead: g.count > 1 ? `${g.count}×` : undefined, text: g.text, under: g.maps.join(", ") || "Any map" })),
      ...items.filter((i) => i.quest === quest).map((i) => item(i, "")),
    ],
    "No active quests in the logs",
  );
}

const POWER_SPAN_MS = 30 * 60_000;
/** Readings come every 3 s. A longer break than this is a break in the drawing too. */
const POWER_BREAK_MS = 20_000;

/** What the GPU and the CPU drew. Each is what the part itself reports, so this is not the whole PC. */
function renderPower(all: NonNullable<Snapshot["power"]>): void {
  const now = all.at(-1);
  const watts = (id: string, v: number | null | undefined): void => (v == null ? text(id, DASH) : unit(id, String(Math.round(v)), "W"));
  const sums = all.map(([, gpu, cpu]) => (gpu ?? 0) + (cpu ?? 0));
  const peak = Math.max(0, ...sums);
  text("powerNow", now ? String(Math.round(sums[sums.length - 1])) : DASH);
  watts("powerGpu", now?.[1]);
  watts("powerCpu", now?.[2]);
  watts("powerMean", sums.length ? sums.reduce((a, b) => a + b, 0) / sums.length : null);
  watts("powerPeak", sums.length ? peak : null);

  const W = 680;
  const H = 118;
  const top = Math.max(200, Math.ceil(peak / 200) * 200);
  text("powerTop", `${top} W`);
  text("powerMid", `${top / 2} W`);
  const from = Date.now() - POWER_SPAN_MS;
  const x = (at: number): string => (Math.max(0, (at - from) / POWER_SPAN_MS) * W).toFixed(1);
  const y = (w: number): string => (H - (w / top) * H).toFixed(1);
  const runs: (typeof all)[] = [];
  all.forEach((p, i) => (i && p[0] - all[i - 1][0] <= POWER_BREAK_MS ? runs[runs.length - 1].push(p) : runs.push([p])));
  let gpuArea = "";
  let cpuArea = "";
  let seam = "";
  for (const run of runs) {
    const edge = run.map(([at, gpu]) => `${x(at)} ${y(gpu ?? 0)}`);
    const sum = run.map(([at, gpu, cpu]) => `${x(at)} ${y((gpu ?? 0) + (cpu ?? 0))}`);
    gpuArea += `M${x(run[0][0])} ${H}L${edge.join("L")}L${x(run[run.length - 1][0])} ${H}Z`;
    cpuArea += `M${edge.join("L")}L${sum.reverse().join("L")}Z`;
    seam += `M${edge.join("L")}`;
  }
  $("powerGpuArea").setAttribute("d", gpuArea);
  $("powerCpuArea").setAttribute("d", cpuArea);
  $("powerSeam").setAttribute("d", seam);
  $("powerGrid").setAttribute("d", `M0 0.5H${W}M0 ${H / 2}H${W}M0 ${H - 0.5}H${W}`);
}

/** The chart Claude picked. Its words are only ever set as text. */
let visualDrawn = "";
function renderVisual(v: Snapshot["visual"]): void {
  const key = JSON.stringify(v);
  if (key === visualDrawn) return;
  visualDrawn = key;
  const c = v.busy ? null : v.chart;
  text("visualTitle", v.busy ? "Picking a chart" : (c?.title ?? (v.error ? "No chart" : "No chart yet")));
  text("visualNote", v.busy ? "Claude is reading your raids, matches, power and crashes." : (v.error ?? c?.note ?? "Hold the Power key and Claude picks one."));
  $("visualBars").toggleAttribute("hidden", c?.kind !== "bars");
  $("visualPlot").toggleAttribute("hidden", !c || c.kind === "bars");
  if (!c) return;
  const top = Math.max(...c.points.map((p) => p.value), 0) || 1;
  const say = (n: number): string => (n >= 100 ? String(Math.round(n)) : String(n));
  const el = (tag: string, cls: string, words = ""): HTMLElement => Object.assign(document.createElement(tag), { className: cls, textContent: words });
  if (c.kind === "bars") {
    $("visualBars").replaceChildren(
      ...c.points.flatMap((p, i) => {
        const track = el("span", i ? "track" : "track best");
        const bar = document.createElement("i");
        bar.style.width = `${Math.max(0, p.value / top) * 100}%`;
        track.append(bar);
        const value = el("b", "", say(p.value));
        // An average says how many it is made of.
        value.append(el("small", "", c.unit ? ` ${c.unit} · ${p.n} ${c.rows.split(" ").pop()}` : ` ${c.rows}`));
        return [el("span", "name", p.label), track, value];
      }),
    );
    return;
  }
  const W = 740;
  const H = 180;
  const step = W / c.points.length;
  const x = (i: number): number => (i + 0.5) * step;
  const y = (n: number): number => H - (Math.max(0, n) / top) * H;
  const line = c.kind === "line";
  $("visualBase").setAttribute("d", `M0 0.5H${W}M0 ${H - 0.5}H${W}`);
  $("visualFill").setAttribute("d", line ? "" : c.points.map((p, i) => `M${(x(i) - step * 0.36).toFixed(1)} ${H}V${y(p.value).toFixed(1)}h${(step * 0.72).toFixed(1)}V${H}Z`).join(""));
  $("visualLine").setAttribute("d", line ? `M${c.points.map((p, i) => `${x(i).toFixed(1)} ${y(p.value).toFixed(1)}`).join("L")}` : "");
  text("visualTop", `${say(top)} ${c.unit || c.rows}`);
  // A date is shown without its year. Only as many labels as have room, always with the last.
  const labels = c.points.map((p) => p.label.replace(/^\d{4}-(\d\d)-(\d\d)$/, "$1/$2"));
  const every = Math.ceil(c.points.length / Math.floor(W / (Math.max(...labels.map((l) => l.length)) * 9 + 24)));
  $("visualTicks").replaceChildren(
    ...labels.flatMap((l, i) => {
      if ((labels.length - 1 - i) % every) return [];
      const tick = el("span", "tick", l);
      tick.style.left = `${x(i)}px`;
      return [tick];
    }),
  );
}

const CAUSES: Record<Crash["cause"], [string, string]> = {
  memory: ["Out of memory", "Windows had no memory left to give the game."],
  driver: ["Driver reset", "The graphics driver stopped and restarted."],
  froze: ["Froze", "The game stopped answering and was closed."],
  crashed: ["Crashed", "No sign of a memory or graphics driver problem."],
};

/** The numbers behind a crash. When memory ran out, those are who held it. */
function renderCrash(c: Crash): void {
  const at = new Date(c.at).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  if (shown === "crash") text("ctx", c.game);
  text("crashLabel", c.times > 1 ? `${at} · ${c.times} times in 24 hours` : at);
  text("crashCause", CAUSES[c.cause][0]);
  text("crashNote", CAUSES[c.cause][1]);
  const cells: [string, string][] = c.memory
    ? [["All programs", `${Math.round(c.memory.used_gb)} / ${Math.round(c.memory.limit_gb)} GB`], ...c.memory.top.map(([name, gb]): [string, string] => [name, `${gb.toFixed(1)} GB`])].slice(0, 3) as [string, string][]
    : [["In", c.module ?? DASH], ["GPU before it", c.gpu_c == null ? DASH : `${c.gpu_c}°C`]];
  const html = JSON.stringify(cells);
  const box = $("crashCells");
  if (box.dataset.cells === html) return;
  box.dataset.cells = html;
  box.replaceChildren(
    ...cells.map(([name, value]) => {
      const cell = Object.assign(document.createElement("div"), { className: "cell" });
      cell.append(Object.assign(document.createElement("span"), { className: "label", textContent: name }), Object.assign(document.createElement("b"), { textContent: value }));
      return cell;
    }),
  );
}

function render(snap: Snapshot): void {
  const { line, gpu, ingame } = snap;

  // Header and footer: what the panel is reacting to.
  text("ctx", shown === "clock" ? dateLine() : shown === "gunsmith" ? "Gunsmith" : snap.scene === "desk" ? (snap.focus ?? "Desktop") : (snap.tarkov && snap.scene !== "game" ? (snap.tarkov.raid?.map ?? "Tarkov") : (snap.game ?? "Game")));
  if (snap.tarkov) renderTarkov(snap.tarkov, snap);
  if (snap.gunsmith) renderGunsmith(snap.gunsmith, !!snap.tarkov);
  if (snap.coach) renderCoach(snap.coach);
  if (shown === "chat") renderChat(snap.chat);
  if (snap.crash) renderCrash(snap.crash);
  if (snap.power) renderPower(snap.power);
  renderVisual(snap.visual);
  text("note", !line.online ? "No internet" : gpu && gpu.temp_c >= GPU_HOT_C ? "GPU hot" : snap.hold ? "Held" : "");

  // Clock page strip.
  if (line.online) unit("idlePing", ms(line.avg_ms), "ms");
  else text("idlePing", "Off");
  if (gpu) unit("idleGpu", String(gpu.temp_c), "°C");
  else text("idleGpu", DASH);
  // Tabbed out of a raid: the time it has left, in place of the CPU.
  const raid = snap.scene === "away" ? snap.tarkov?.raid : null;
  text("idleCpuLabel", raid ? raid.map : "CPU");
  if (raid) text("idleCpu", raid.since ? raidClock(raid).time : "Loading");
  else unit("idleCpu", String(Math.round(snap.cpu_pct)), "%");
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
  text("commit", snap.commit_limit_gb ? `${snap.commit_gb.toFixed(1)} / ${Math.round(snap.commit_limit_gb)} GB` : DASH);
}

// ---------- polling ----------

let busy = false;
let again = false;
let last: Snapshot | null = null;

async function poll(): Promise<void> {
  // A key pressed while an answer is on its way may not be in it.
  if (busy) {
    again = true;
    return;
  }
  busy = true;
  const told = shown;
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
  if (last) {
    stage.dataset.scene = last.scene;
    show(pick(last));
  }
  if (last) render(last);
  else {
    text("ctx", shown === "clock" ? dateLine() : "Rig Doctor");
    text("note", "Waiting for data");
  }
  // The deck marks the key of the page on screen, so it hears of a change now.
  if (again || shown !== told) {
    again = false;
    void poll();
  }
}

show("clock");
text("ctx", dateLine());
void poll();
setInterval(() => void poll(), 1000);
void listen("panel:look", () => void poll());
