// Voxren's coaching on the mini screen: the call, the lane plan, the two laners, and in Arena the cards
// or items to weigh up. The words are the coach's own and are only ever set as text. Pictures are
// League's, shown bare, and take no room when they can't be fetched.
import { invoke } from "@tauri-apps/api/core";

interface Side {
  champion: string;
  level: number;
  cs: number;
  kills: number;
  deaths: number;
  assists: number;
  items: number[];
  spells: string[];
}
interface Call {
  moment: string;
  at_sec: number;
  action: string;
  why: string | null;
  fact: string | null;
  about: string | null;
}
interface PlanRow {
  label: string;
  cue: string | null;
  action: string;
  art: string[];
}
interface Board {
  cards: boolean;
  gold: number | null;
  sub: string | null;
  about: string | null;
  coach: string | null;
  rows: { name: string; tier: string; id: number | null; note: string | null; coach: string | null }[];
}
/** `Coach` in src-tauri/src/coach.rs. */
export interface Coach {
  on: boolean;
  home: "call" | "plan" | null;
  fresh: boolean;
  sec: number;
  me: Side | null;
  foe: Side | null;
  call: Call | null;
  back: number;
  plan: PlanRow[];
  from: number;
  arena: Board | null;
}

/** Rows of the plan on screen at once. The deck's keys step by the same number (src-tauri/src/coach.rs). */
const ROWS = 4;

/** Lines on a 24 by 24 grid, as on the deck's keys. */
const ICONS = {
  skull: "M12 3a8 8 0 0 0-8 8c0 3 1.5 4.5 3 5.5V20h10v-3.5c1.5-1 3-2.5 3-5.5a8 8 0 0 0-8-8zM10.5 20v-2.5M13.5 20v-2.5M8.5 11.5h1M14.5 11.5h1",
  swords: "M4 3l12 12M20 3L8 15M5.5 13.5l5 5M18.5 13.5l-5 5M7.5 16.5L4 20M16.5 16.5L20 20",
  warn: "M12 3.5L2.5 20h19zM12 10v4.5M12 17.2v.1",
  up: "M12 20V5M5.5 11.5L12 5l6.5 6.5",
  bag: "M5 8h14l1 13H4zM8.5 8V6.5a3.5 3.5 0 0 1 7 0V8",
  flag: "M5 21V3.5M5 4.5h13l-3 4 3 4H5",
  clock: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0zM12 7v5l3.5 2",
  waves: "M3 9c3-3 6 3 9 0s6 3 9 0M3 16c3-3 6 3 9 0s6 3 9 0",
  cards: "M4 6h9v14H4zM9 3h11v13h-4",
} as const;
type Icon = keyof typeof ICONS;

const MOMENTS: Record<string, [Icon, string]> = {
  start: ["flag", "Lane start"],
  death: ["skull", "You died"],
  kill: ["swords", "Kill"],
  level6: ["up", "Level 6"],
  lead: ["up", "Ahead"],
  item: ["bag", "New item"],
  check: ["clock", "Now"],
};
const LABELS: Record<string, Icon> = { trade: "swords", engage: "swords", kill: "skull", threat: "warn", waves: "waves", window: "clock", scaling: "up", win: "flag", early: "flag", lane: "flag", posture: "flag" };

const $ = <T extends Element = HTMLElement>(id: string): T => document.getElementById(id) as unknown as T;
const make = (tag: string, cls = "", words = ""): HTMLElement => Object.assign(document.createElement(tag), { className: cls, textContent: words });

function sign(name: Icon): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("sign");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}

/** Each picture asked for, by name. A failed one is asked for again next time. */
const pictures = new Map<string, Promise<string>>();
function picture(name: string): HTMLImageElement {
  const img = document.createElement("img");
  img.alt = "";
  let url = pictures.get(name);
  if (!url) {
    url = invoke<ArrayBuffer>("league_picture", { name }).then((b) => URL.createObjectURL(new Blob([b], { type: "image/png" })));
    pictures.set(name, url);
    url.catch(() => pictures.delete(name));
  }
  url.then(
    (u) => (img.src = u),
    () => img.remove(),
  );
  return img;
}

const clock = (s: number): string => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
const sentence = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** Redraws a page only when something in it changed, so its pictures don't blink. */
const drawn: Record<string, string> = {};
function changed(page: string, what: unknown): boolean {
  const key = JSON.stringify(what);
  if (drawn[page] === key) return false;
  drawn[page] = key;
  return true;
}

function head(id: string, icon: Icon, words: string, sec: number | null): void {
  $(id).replaceChildren(sign(icon), make("span", "", words), make("b", "", sec == null ? "" : clock(sec)));
}

function renderBoard(b: Board): void {
  head("callHead", b.cards ? "cards" : "bag", b.cards ? "Cards on offer" : "Shop", null);
  if (b.gold != null && !b.cards) $("callHead").lastElementChild!.textContent = `${b.gold} g`;
  const rows = b.rows.slice(0, 4).map((r) => {
    const li = make("li");
    const box = make("div");
    box.append(make("p", "", r.name), make("small", "", r.coach ?? r.note ?? ""));
    li.append(make("b", r.tier === "S" ? "tier best" : "tier", r.tier), box);
    if (r.id != null) li.append(picture(`item/${r.id}`));
    return li;
  });
  const list = make("ul", "coach-rows");
  list.append(...rows);
  // What the coach said of the augment taken last, while there is room for it.
  const plan = b.coach && !b.cards && rows.length < 4 ? [make("p", "why", b.about ? `${b.about}: ${b.coach}` : b.coach)] : [];
  $("callBody").replaceChildren(list, ...plan);
  $("callFoot").replaceChildren();
}

function renderCall(c: Coach): void {
  if (c.arena) return changed("call", c.arena) ? renderBoard(c.arena) : undefined;
  if (!c.call || !changed("call", [c.call, c.back, c.plan[0]])) return;
  const { moment, at_sec, action, why, fact, about } = c.call;
  const [icon, word] = MOMENTS[moment] ?? MOMENTS.check;
  head("callHead", icon, fact ?? word, at_sec);
  const words = make("div");
  // A long call is set smaller rather than cut.
  words.append(make("p", action.length > 60 ? "do long" : "do", sentence(action)), make("p", "why", why ? sentence(why) : ""));
  const body = make("div", "call");
  if (about) body.append(picture(`champion/${about}`));
  body.append(words);
  $("callBody").replaceChildren(body);
  const next = c.plan.find((r) => r.art.length) ?? c.plan[0];
  if (c.back) $("callFoot").replaceChildren(sign("clock"), make("span", "", `${c.back} newer`));
  else if (next) $("callFoot").replaceChildren(sign(LABELS[next.label.toLowerCase()] ?? "flag"), make("span", "", sentence(next.action)), ...next.art.map((a) => picture(a)));
  else $("callFoot").replaceChildren();
}

function renderPlan(c: Coach): void {
  if (!changed("plan", [c.plan, c.from, c.me?.champion, c.foe?.champion])) return;
  const sets = Math.ceil(c.plan.length / ROWS);
  const top = $("planHead");
  top.replaceChildren();
  if (c.me) top.append(picture(`champion/${c.me.champion}`));
  if (c.foe) top.append(make("span", "", "into"), picture(`champion/${c.foe.champion}`));
  top.append(make("span", "", "Lane plan"), make("b", "", sets > 1 ? `${c.from / ROWS + 1}/${sets}` : ""));
  $("planRows").replaceChildren(
    ...c.plan.slice(c.from, c.from + ROWS).map((r) => {
      const li = make("li");
      const box = make("div");
      box.append(make("p", "", sentence(r.action)), make("small", "", r.cue ? sentence(r.cue) : r.label));
      li.append(sign(LABELS[r.label.toLowerCase()] ?? "flag"), box, ...r.art.map((a) => picture(a)));
      return li;
    }),
  );
}

function renderMatchup(c: Coach): void {
  const { me, foe } = c;
  if (!me || !foe || !changed("matchup", [me, foe, c.call?.action, c.sec])) return;
  head("matchupHead", "swords", `${me.champion} into ${foe.champion}`, c.sec);
  if (!changed("sides", [me, foe])) return;
  const side = (s: Side): HTMLElement => {
    const el = make("div", "side");
    const items = make("div", "items");
    items.append(...s.items.map((i) => picture(`item/${i}`)));
    el.append(picture(`champion/${s.champion}`), items);
    return el;
  };
  const score = (s: Side): string => `${s.kills}/${s.deaths}/${s.assists}`;
  const facts = make("div", "facts");
  for (const [word, a, b] of [["level", me.level, foe.level], ["farm", me.cs, foe.cs], ["score", score(me), score(foe)]]) facts.append(make("b", "", String(a)), make("span", "", String(word)), make("b", "dim", String(b)));
  $("matchupBody").replaceChildren(side(me), facts, side(foe));
}

export function renderCoach(c: Coach): void {
  renderCall(c);
  renderPlan(c);
  renderMatchup(c);
}

/** Whether a page the deck holds has anything on it now. */
export function coachHas(c: Coach | null, page: string): boolean {
  if (!c?.home) return false;
  return page === "call" ? !!(c.call || c.arena) : page === "plan" ? c.plan.length > 0 : !!(c.me && c.foe);
}
