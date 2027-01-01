// The Tarkov view in the app's own window: the player's kits with the one to take, the guns the
// Gunsmith wants built, and the deck's keys for the mini screen as buttons, one for each page.
// Everything comes from `loadout_read` (src-tauri/src/loadout.rs). It works with the game closed.
//
// The button stays hidden where Tarkov isn't followed (macOS, Linux, the replay backend).

import type { Backend } from "./backend";
import { icon, large } from "./tarkov-map";

export interface Piece {
  id: string;
  name: string;
  count: number;
}
export interface Kit {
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
/** A gun a quest wants built. */
export interface Build {
  quest: string;
  gun: string;
  picture: string;
  wiki: string;
  active: boolean;
  level: number;
  specs: [string, string][];
  parts: Piece[];
  /** Kinds of part where any one will do. */
  any: string[];
}
export interface Kits {
  map: string | null;
  pick: number;
  all: Kit[];
}
interface Loadout {
  supported: boolean;
  playing: boolean;
  raid: boolean;
  kits: Kits;
  bench: { all: Build[]; at: number };
  /** The page on the mini screen, or null when there is no such display. */
  mini: string | null;
}

export interface LoadoutUi {
  readonly open: boolean;
  toggle: (open?: boolean) => void;
}

const EVERY_MS = 2000;

/** The keys: what each says, what it presses, the page it brings up, and whether it needs the game. */
const PAGES: [string, string, string, boolean][] = [
  ["Map", "/tarkov/map", "map", true],
  ["Quests", "/panel/quests", "quests", true],
  ["Items", "/panel/items", "items", true],
  ["Kits", "/panel/kits", "kits", true],
  ["Gunsmith", "/panel/gunsmith", "gunsmith", false],
  ["Raid", "/panel/raid", "raid", true],
  ["History", "/panel/history", "history", true],
  ["Internet", "/panel/net", "net", false],
  ["Hardware", "/panel/sys", "sys", false],
];
const STEER: [string, string][] = [
  ["Previous", "/tarkov/previous"],
  ["Next", "/tarkov/next"],
  ["Next map", "/tarkov/map/other"],
  ["Zoom", "/tarkov/zoom"],
  ["Extracts / quests", "/tarkov/layer"],
];

const el = (tag: string, cls = "", words = ""): HTMLElement => Object.assign(document.createElement(tag), { className: cls, textContent: words });
function button(words: string, press: () => void, cls = "btn"): HTMLButtonElement {
  const b = el("button", cls, words) as HTMLButtonElement;
  b.type = "button";
  b.addEventListener("click", press);
  return b;
}
function picture(id: string, from = icon): HTMLImageElement {
  const img = document.createElement("img");
  img.alt = "";
  from(id).then(
    (url) => (img.src = url),
    () => img.remove(),
  );
  return img;
}
function pieces(all: Piece[], any: string[] = []): HTMLElement {
  const ul = el("ul", "tk-pieces");
  for (const p of all) {
    const li = el("li");
    li.append(picture(p.id), el("span", "", p.count > 1 ? `${p.count}× ${p.name}` : p.name));
    ul.append(li);
  }
  for (const a of any) ul.append(el("li", "any", a));
  return ul;
}

/** `opening` closes the views this one can't be open beside. */
export function mountLoadout(api: Backend, opener: HTMLButtonElement, root: HTMLElement, opening: () => void): LoadoutUi {
  root.innerHTML = `
    <div class="tk-list">
      <div class="seg" role="group" aria-label="Show"><button class="btn" type="button" data-tab="kits">Kits</button><button class="btn" type="button" data-tab="guns">Gunsmith</button></div>
      <div class="rank" role="listbox" data-list></div>
      <div class="tk-file"><button class="btn tiny" type="button" data-pick-file>Load kits file</button><input type="file" accept=".json,application/json" hidden data-file /></div>
    </div>
    <div class="tk-detail">
      <div class="tk-body" data-body></div>
    </div>
    <div class="tk-keys">
      <div class="label"><span>Mini screen</span></div>
      <div class="foot" data-mini></div>
      <div class="tk-pad" data-pages></div>
      <div class="tk-pad" data-steer></div>
      <div class="foot" data-said role="status"></div>
    </div>`;
  const at = <T extends HTMLElement>(name: string): T => root.querySelector<T>(`[data-${name}]`)!;
  const file = at<HTMLInputElement>("file");
  let open = false;
  let tab: "kits" | "guns" = "kits";
  let now: Loadout | null = null;
  let drawn = "";
  /** What the player picked here, by name. Null is the one to take, or the first gun. */
  const picked: Record<"kits" | "guns", string | null> = { kits: null, guns: null };
  const gunKey = (b: Build): string => `${b.quest}/${b.gun}`;

  function said(words: string): void {
    at("said").textContent = words;
  }
  async function press(key: string): Promise<void> {
    try {
      await api.call("deck_press", { key });
      said("");
    } catch (e) {
      said(String(e));
    }
    await read();
  }

  const pageKeys = PAGES.map(([words, key, page, game]) => ({ page, game, b: button(words, () => void press(key)) }));
  const steerKeys = STEER.map(([words, key]) => button(words, () => void press(key)));
  const auto = button("Automatic", () => void press("/panel/auto"));
  auto.title = "Let the mini screen pick its own page again";
  at("pages").append(...pageKeys.map((k) => k.b));
  at("steer").append(...steerKeys, auto);

  function heading(title: string, state: string, under: string, id: string, step: (by: number) => void): HTMLElement {
    const top = el("div", "tk-top");
    const words = el("div");
    words.append(el("div", "label", state), el("h2", "", title), el("p", "", under));
    const nav = el("div", "tk-nav");
    const [back, on] = [button("Previous", () => step(-1), "btn"), button("Next", () => step(1), "btn")];
    [back.dataset.step, on.dataset.step] = ["-1", "1"];
    nav.append(back, on);
    const right = el("div", "tk-right");
    right.append(nav, picture(id, large));
    top.append(words, right);
    return top;
  }

  function render(): void {
    if (!now) return;
    const { kits, bench, playing, raid, mini } = now;
    const key = JSON.stringify([now, tab, picked]);
    if (key === drawn) return;
    drawn = key;
    for (const b of root.querySelectorAll<HTMLButtonElement>("[data-tab]")) b.setAttribute("aria-pressed", String(b.dataset.tab === tab));
    root.querySelector<HTMLElement>(".tk-file")!.hidden = tab !== "kits";
    const names = tab === "kits" ? kits.all.map((k) => k.name) : bench.all.map(gunKey);
    const first = tab === "kits" ? kits.pick : 0;
    const found = picked[tab] === null ? -1 : names.indexOf(picked[tab]!);
    const i = found < 0 ? first : found;
    const choose = (n: number): void => {
      picked[tab] = names[(n + names.length) % names.length];
      render();
      root.querySelector(`[data-list] [aria-selected="true"]`)?.scrollIntoView({ block: "nearest" });
    };

    // Redrawing must not take the focus from someone going through it with the keyboard.
    const focused = document.activeElement as HTMLElement | null;
    const inList = !!focused && at("list").contains(focused);
    const step = focused && at("body").contains(focused) ? focused.dataset.step : undefined;
    const row = (name: string, under: string, mark: string, n: number): HTMLElement => {
      const r = el("div", "r");
      r.setAttribute("role", "option");
      r.setAttribute("aria-selected", String(n === i));
      r.tabIndex = n === i ? 0 : -1;
      r.append(el("span", "nm", name), mark ? el("span", "chip fill", mark) : el("span"), el("span", "br", under));
      r.addEventListener("click", () => choose(n));
      return r;
    };
    at("list").replaceChildren(
      ...(tab === "kits"
        ? kits.all.map((k, n) => row(k.name, k.gun.name, n === kits.pick ? "Take" : "", n))
        : bench.all.map((b, n) => row(b.gun, b.quest, b.active ? "Now" : "", n))),
    );
    at("list").onkeydown = (e) => {
      const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (!by) return;
      e.preventDefault();
      choose(i + by);
    };

    const body = at("body");
    if (!names.length) {
      body.replaceChildren(
        el("h2", "", tab === "kits" ? "No kits yet" : "No gun to build yet"),
        el("p", "", tab === "kits" ? "Load a kits file, and they show here and on the mini screen." : "Start Tarkov once with Rig Doctor open. It reads your quests, and the guns stay here after you close the game."),
      );
    } else if (tab === "kits") {
      const k = kits.all[i];
      const forMaps = k.maps.length ? `For ${k.maps.join(", ")}` : k.role;
      const state = i === kits.pick ? (kits.map ? `Take this on ${kits.map}` : "Your first pick") : forMaps;
      body.replaceChildren(
        heading(k.gun.name, state, [`${k.ammo.count}× ${k.ammo.name}`, k.cost ? `about ${Math.round(k.cost / 1000)}k ₽` : ""].filter(Boolean).join(" · "), k.gun.picture ?? k.gun.id, (by) => choose(i + by)),
        el("p", "tk-how", k.how),
        pieces(k.gear),
        ...(k.quests.length ? [el("p", "foot", `Counts for ${k.quests.join(", ")}`)] : []),
        ...(playing ? [] : [el("p", "foot", "While Tarkov runs, the kit for your map is marked.")]),
      );
    } else {
      const b = bench.all[i];
      const specs = el("dl", "tk-specs");
      for (const [name, value] of b.specs) {
        const cell = el("div");
        cell.append(el("dt", "", name), el("dd", "", value));
        specs.append(cell);
      }
      const wiki = Object.assign(el("a", "", "See an example build on the wiki"), { href: b.wiki, target: "_blank", rel: "noopener" });
      wiki.dataset.external = "";
      const foot = el("p", "foot");
      if (b.wiki.startsWith("https://")) foot.append(wiki);
      body.replaceChildren(heading(b.gun, b.active ? "Build now" : b.level ? `From level ${b.level}` : "Later", b.quest, b.picture, (by) => choose(i + by)), specs, pieces(b.parts, b.any), foot);
    }
    if (inList) root.querySelector<HTMLElement>(`[data-list] [aria-selected="true"]`)?.focus();
    else if (step) body.querySelector<HTMLElement>(`[data-step="${step}"]`)?.focus();

    at("mini").textContent = mini === null ? "No mini screen is plugged in." : playing ? "Press a page to show it." : "The grey ones need Tarkov running.";
    for (const { page, game, b } of pageKeys) {
      b.disabled = mini === null || (game && !playing) || (page === "gunsmith" && (raid || !bench.all.length));
      b.setAttribute("aria-pressed", String(mini === page));
    }
    for (const b of steerKeys) b.disabled = mini === null || !playing;
    auto.disabled = mini === null;
  }

  async function read(): Promise<void> {
    try {
      now = await api.call<Loadout>("loadout_read");
      opener.hidden = !now.supported;
      if (open) render();
    } catch {
      // No such command (the replay backend): there is nothing to show.
      opener.hidden = true;
    }
  }

  function toggle(to = !open): void {
    if (to === open) return;
    if (to) opening();
    open = to;
    root.hidden = !to;
    root.parentElement!.classList.toggle("tarkov-open", to);
    opener.setAttribute("aria-pressed", String(to));
    if (to) {
      render();
      void read();
    }
  }

  opener.addEventListener("click", () => toggle());
  root.addEventListener("click", (e) => {
    const to = (e.target as HTMLElement).dataset.tab as typeof tab | undefined;
    if (!to) return;
    tab = to;
    render();
  });
  at("pick-file").addEventListener("click", () => file.click());
  file.addEventListener("change", async () => {
    const f = file.files?.[0];
    file.value = "";
    if (!f) return;
    try {
      await api.call("loadout_kits", { text: await f.text() });
      picked.kits = null;
      said("Kits loaded.");
    } catch (e) {
      said(String(e));
    }
    await read();
  });
  setInterval(() => open && !document.hidden && void read(), EVERY_MS);
  void read();
  return {
    get open() {
      return open;
    },
    toggle,
  };
}
