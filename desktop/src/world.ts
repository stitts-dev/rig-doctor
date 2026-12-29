// The live world, shared by the desktop wallpaper (wallpaper.ts) and the app's window (main.ts): the
// layers on the globe (globe-extras.ts, space.ts), the home view (home-view.ts), the World and Home
// switch in the bottom left that goes between them, and the menu in the bottom right that turns
// each layer on and off. The two
// windows keep one set of switches: a layer turned off in one goes off in the other.
//
// Nothing here draws, asks or waits on a timer unless its window can be seen (`setActive`).

import { GlobeExtras, LAYERS, type Beacon, type Layer, type Spot, type Tle } from "./globe-extras";
import { HomeView, type Agent, type Device } from "./home-view";
import { Space, SPACE_LAYERS, type Launch, type SpaceLayer } from "./space";
import { LANDMARKS } from "./landmarks";
import { followPerf } from "./perf";
import type { RouteGlobe } from "./globe";
import type { Passport } from "./passport";
import type { SatFact } from "./sat-info";
import { haversineKm } from "./geo";
import { town } from "./route";
import type { Config, Conn, Geo } from "./types";

/** How often the connections are read while the desktop is showing. */
const REFRESH_MS = 15_000;
/** How often the devices on the network are read. They come and go slowly. */
const DEVICES_MS = 60_000;
/** How long the dive into this PC, and the way back out, takes. */
const DIVE_MS = 1300;
/** Most places drawn at once, busiest first. */
const MAX_ARCS = 40;
/** Around this PC only the busiest few places get a tower: the rest would pile up. They still count in their region's card. */
const NEAR_HOME_KM = 1300;
const NEAR_HOME_MAX = 2;
/** How often the passport and the relays are read again: they change when a trace finishes. */
const HISTORY_MS = 10 * 60_000;
/** How often the satellites' orbits are asked for. The backend keeps them a day. */
const ORBITS_MS = 6 * 3600_000;
/** The menu lights up while the pointer is this close to its corner, in px. */
const MENU_NEAR = 420;
// ".2": the cables now start off, so settings kept from before start over.
const PREFS = "wallpaper.prefs.2";

/** The menu's switches, in order. "route" is drawn by the globe itself, "models" is how the satellites are drawn, orbits, moon and launches are space.ts's, and the last three belong to the home view; the rest are globe-extras layers. */
export type Switch = Layer | SpaceLayer | "route" | "models" | "agents" | "devices" | "said";
const isLayer = (s: Switch): s is Layer => (LAYERS as readonly string[]).includes(s);
const isSpace = (s: Switch): s is SpaceLayer => (SPACE_LAYERS as readonly string[]).includes(s);
/** How often the launch schedule is asked for. The backend keeps it an hour. */
const LAUNCHES_MS = 30 * 60_000;
const LAYER_NAMES: Record<Switch, string> = {
  towers: "Live traffic",
  route: "Traced route",
  history: "Route history",
  beacons: "Relays and game network",
  cables: "Undersea cables",
  daylight: "Day and night",
  satellites: "Satellites",
  models: "Satellite models",
  orbits: "GPS and high orbits",
  moon: "The Moon",
  launches: "Rocket launches",
  regions: "Region glow",
  agents: "Agents",
  devices: "Devices",
  said: "What agents said",
};
/** The switches as the menu shows them. The last group is the home view's, and the only one shown there. */
const GROUPS: [string, Switch[]][] = [
  ["Traffic", ["towers", "route", "history", "beacons", "cables"]],
  ["Map", ["daylight", "regions"]],
  ["Space", ["satellites", "models", "orbits", "moon", "launches"]],
  ["Home", ["agents", "devices", "said"]],
];
const SWITCHES: Switch[] = GROUPS.flatMap(([, list]) => list);

type Prefs = Record<Switch | "spin", boolean>;

/** What the menu last set: each layer, and whether the wallpaper's globe turns. Kept between launches. */
function readPrefs(): Prefs {
  const prefs: Prefs = { towers: true, route: true, history: true, beacons: true, cables: false, daylight: true, satellites: true, models: true, orbits: true, moon: true, launches: true, regions: true, agents: true, devices: true, said: true, spin: true };
  try {
    const saved = JSON.parse(localStorage.getItem(PREFS) ?? "{}") as Record<string, unknown>;
    for (const k of Object.keys(prefs) as (keyof Prefs)[]) if (typeof saved[k] === "boolean") prefs[k] = saved[k] as boolean;
  } catch {
    // Unreadable settings: everything stays on.
  }
  return prefs;
}

export interface Home {
  lat: number;
  lng: number;
  label: string;
}

/** A place this PC is talking to: the programs that are, and over how many connections. */
export interface Busy {
  g: Geo;
  procs: Set<string>;
  n: number;
}

export interface WorldOptions {
  globe: RouteGlobe;
  globeEl: HTMLElement;
  homeEl: HTMLElement;
  /** Holds the World and Home switch. */
  nav: HTMLElement;
  menu: HTMLElement;
  call: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
  /** Hears the backend's events. */
  on: <T>(event: string, handler: (payload: T) => void) => void;
  /** Set in the app's window, whose globe turns by its own Spin button. None on the wallpaper. */
  app?: {
    spinning: () => boolean;
    /** Turns it on or off and says which. */
    spin: () => boolean;
    /** The wallpaper's own switch, where this PC can show one. */
    wallpaper?: { on: () => boolean; toggle: () => void };
  };
  /** After each look at the connections, busiest place first. */
  onTraffic?: (conns: Conn[], busiest: Busy[]) => void;
  /** Along with the slow layers. */
  onSlow?: () => void;
  /** The traced route was turned on or off. */
  onRoute?: () => void;
}

export interface World {
  prefs: Readonly<Prefs>;
  /** Finds where these addresses are, into `places`. */
  locate: (ips: string[]) => Promise<void>;
  places: ReadonlyMap<string, Geo | null>;
  /** Whether the window can be seen: nothing draws or asks while it can't. */
  setActive: (on: boolean) => void;
  isActive: () => boolean;
  setHome: (at: Home) => void;
  /** Hides the layers while another view has the globe. */
  setAside: (on: boolean) => void;
  /** Writes the menu again, after something it shows changed elsewhere. */
  refill: () => void;
}

export function mountWorld(o: WorldOptions): World {
  const { globe, app } = o;
  const call = o.call;
  /** How high the view of this PC is, the same as the app's own Home button there. */
  const HOME_ALT = app ? 1.3 : 1.6;
  const extras = new GlobeExtras(globe, o.globeEl);
  const space = new Space(globe, o.globeEl);
  const prefs = readPrefs();
  /** One of the app's own views (History, Test relay...) has the globe: the layers stand aside. */
  let aside = false;
  const showLayer = (s: Layer | SpaceLayer): void => (isLayer(s) ? extras.setLayer(s, prefs[s] && !aside) : space.setLayer(s, prefs[s] && !aside));
  for (const s of [...LAYERS, ...SPACE_LAYERS]) showLayer(s);
  extras.setSatModels(prefs.models);

  let home: Home | null = null;
  let timer = 0;
  let historyAt = 0;
  let orbitsAt = 0;
  let launchesAt = 0;
  let cablesLoaded = false;
  let active = false;
  /** What is at this PC, as last read, and the page that shows it. */
  let agents: Agent[] = [];
  let devices: Device[] = [];
  let devicesAt = 0;
  /** Which look at this PC was asked for last, and which ones the lists are from. */
  let homeAsked = 0;
  let agentsFrom = 0;
  let devicesFrom = 0;
  let inside = false;
  let diveTimer = 0;
  followPerf(app ? "app" : "wallpaper", globe);
  /** Where each address is, kept for the life of the page: an address doesn't move. */
  const places = new Map<string, Geo | null>();

  async function locate(ips: string[]): Promise<void> {
    const missing = ips.filter((ip) => !places.has(ip));
    if (!missing.length) return;
    for (const ip of missing) places.set(ip, null);
    for (const g of await call<Geo[]>("geolocate", { ips: missing })) if (g.status === "success") places.set(g.query, g);
  }

  async function refresh(): Promise<void> {
    if (!home) return;
    try {
      const conns = await call<Conn[]>("list_connections");
      // One arc per place, labelled with the programs talking to it.
      const byIp = new Map<string, Set<string>>();
      for (const c of conns) byIp.set(c.remote_ip, (byIp.get(c.remote_ip) ?? new Set()).add(c.process));
      await locate([...byIp.keys()]);
      if (!active) return;
      const spots = new Map<string, Busy>();
      for (const [ip, procs] of byIp) {
        const g = places.get(ip);
        if (g?.lat == null || g.lon == null) continue;
        const key = `${g.lat.toFixed(1)},${g.lon.toFixed(1)}`;
        const spot = spots.get(key) ?? { g, procs: new Set<string>(), n: 0 };
        for (const p of procs) spot.procs.add(p);
        spot.n += 1;
        spots.set(key, spot);
      }
      const busiest = [...spots.values()].sort((a, b) => b.n - a.n).slice(0, MAX_ARCS);
      let near = 0;
      const drawn = new Set(busiest.filter(({ g }) => haversineKm(home!.lat, home!.lng, g.lat!, g.lon!) > NEAR_HOME_KM || near++ < NEAR_HOME_MAX));
      extras.setTowers(busiest.map((b): Spot => ({ lat: b.g.lat!, lng: b.g.lon!, n: b.n, title: b.g.city ? town(b.g.city) : b.g.query, sub: [...b.procs].slice(0, 2).join(", "), hidden: !drawn.has(b) })));
      o.onTraffic?.(conns, busiest);
    } catch {
      // The list couldn't be read this time. The last picture stays up.
    }
  }

  /** The slow-changing layers: where traced routes have been, the relays, and the satellites' orbits. */
  async function refreshSlow(): Promise<void> {
    const now = Date.now();
    if (now - historyAt > HISTORY_MS) {
      historyAt = now;
      try {
        const [passport, config] = await Promise.all([call<Passport>("passport_read"), call<Config>("read_config")]);
        extras.setHistory(passport.cities.map((c) => ({ lat: c.lat, lng: c.lng, n: c.n, title: c.place })));
        // The game's public sites (reference points, not measured here), then what this PC's own traces found.
        const beacons: Beacon[] = LANDMARKS.map((l) => ({ lat: l.lat, lng: l.lng, kind: "Game network (reference)", title: l.place }));
        for (const r of passport.riot) beacons.push({ lat: r.lat, lng: r.lng, kind: "Game network entry (traced)", title: r.place });
        for (const r of config.relays) if (r.lat != null && r.lng != null) beacons.push({ lat: r.lat, lng: r.lng, kind: "Relay", title: r.name });
        extras.setBeacons(beacons);
      } catch {
        // Not read this time. What is drawn stays; it is asked for again in a while.
      }
    }
    o.onSlow?.();
    if (prefs.cables && !cablesLoaded) {
      cablesLoaded = true;
      try {
        extras.setCables(((await (await fetch("/cables.json")).json()) as { cables: [number, number][][] }).cables, home ?? undefined);
      } catch {
        cablesLoaded = false;
      }
    }
    if (prefs.launches && now - launchesAt > LAUNCHES_MS) {
      launchesAt = now;
      void call<Launch[]>("wallpaper_launches").then((l) => space.setLaunches(l)).catch(() => {});
    }
    if ((prefs.satellites || prefs.orbits) && now - orbitsAt > ORBITS_MS) {
      orbitsAt = now;
      try {
        const tles = await call<Tle[]>("wallpaper_satellites");
        extras.setSatellites(tles);
        space.setOrbits(tles);
        // What each one is, for its card. Without it the cards go by name alone.
        void call<SatFact[]>("wallpaper_satcat").then((facts) => extras.setSatFacts(facts)).catch(() => {});
      } catch {
        // No current orbits (offline): no satellites are drawn, and it is asked for again in a minute.
        extras.setSatellites([]);
        space.setOrbits([]);
        orbitsAt = now - ORBITS_MS + 60_000;
      }
    }
  }

  // ---------- the home view, and the way between it and the world ----------

  const view = new HomeView(o.homeEl, {
    call,
    refresh: () => {
      devicesAt = 0;
      return refreshHome();
    },
  });
  o.homeEl.inert = true;
  const toWorld = navButton("World", leaveHome);
  const toHome = navButton("Home", enterHome);
  o.nav.append(toWorld, toHome);

  function navButton(text: string, go: () => void): HTMLButtonElement {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = text;
    b.addEventListener("click", go);
    return b;
  }

  /** The switch and the home view, from what was last read and the menu's settings. */
  function drawHome(): void {
    const waiting = prefs.agents ? agents.filter((a) => a.state === "waiting").length : 0;
    toWorld.setAttribute("aria-pressed", String(!inside));
    toHome.setAttribute("aria-pressed", String(inside));
    const count = document.createElement("span");
    count.textContent = `${waiting} waiting`;
    toHome.replaceChildren("Home", ...(waiting ? [count] : []));
    view.update(agents, devices, { agents: prefs.agents, devices: prefs.devices, said: prefs.said });
  }

  /** Reads the sessions, and the devices when they are due. A list that can't be read keeps its last value. */
  async function refreshHome(): Promise<void> {
    const mine = ++homeAsked;
    const now = Date.now();
    const due = prefs.devices && now - devicesAt > DEVICES_MS;
    if (due) devicesAt = now;
    const [a, d] = await Promise.all([
      prefs.agents ? call<Agent[]>("home_agents", { said: prefs.said }).catch(() => null) : null,
      due ? call<Device[]>("home_devices").catch(() => null) : null,
    ]);
    // An older look that comes back late must not write over a newer one, such as a name just given.
    if (a && mine > agentsFrom) (agents = a), (agentsFrom = mine);
    if (d && mine > devicesFrom) (devices = d), (devicesFrom = mine);
    else if (due && !d && mine > devicesFrom) devicesAt = 0;
    if (active) drawHome();
  }

  /** The globe draws only while it can be seen: not behind the home view, nor while the desktop is covered. */
  function drawing(): void {
    globe.setPaused(!active || inside);
    extras.setActive(active && !inside);
    space.setActive(active && !inside);
  }

  function enterHome(): void {
    if (inside) return;
    inside = true;
    o.homeEl.inert = false;
    openPanel(false);
    drawHome();
    if (home) globe.flyTo(home.lat, home.lng, 0.12, DIVE_MS, 0);
    document.body.classList.add("in");
    fillMenu();
    // A device that joined a moment ago is on the list at once.
    devicesAt = 0;
    void refreshHome();
    // The globe keeps drawing until the dive is over, then rests.
    clearTimeout(diveTimer);
    diveTimer = window.setTimeout(() => inside && drawing(), DIVE_MS);
  }

  function leaveHome(): void {
    if (!inside) return;
    inside = false;
    if (o.homeEl.contains(document.activeElement)) toHome.focus();
    o.homeEl.inert = true;
    openPanel(false);
    drawing();
    drawHome();
    if (home) globe.flyTo(home.lat, home.lng, HOME_ALT, DIVE_MS, 16);
    document.body.classList.remove("in");
    fillMenu();
    clearTimeout(diveTimer);
  }

  function setActive(on: boolean): void {
    if (on === active) return;
    active = on;
    drawing();
    clearInterval(timer);
    if (on) {
      const both = () => void Promise.all([refresh(), refreshSlow(), refreshHome()]);
      both();
      timer = window.setInterval(both, REFRESH_MS);
      hintMenu();
    }
  }

  // ---------- the menu ----------

  const { menu } = o;
  const handle = menu.querySelector<HTMLButtonElement>("[data-handle]")!;
  const panel = menu.querySelector<HTMLElement>("[data-panel]")!;
  let hinted = false;

  function savePrefs(): void {
    try {
      localStorage.setItem(PREFS, JSON.stringify(prefs));
    } catch {
      // Not kept this time. The setting still holds until the app closes.
    }
  }

  function openPanel(open: boolean): void {
    panel.hidden = !open;
    handle.setAttribute("aria-expanded", String(open));
    menu.classList.toggle("open", open);
  }

  /** Shows the menu for a few seconds the first time the desktop comes up, so it can be found. */
  function hintMenu(): void {
    if (hinted) return;
    hinted = true;
    menu.classList.add("hint");
    setTimeout(() => menu.classList.remove("hint"), 6000);
  }

  /** Turns a layer on or off here. */
  function turn(s: Switch, on: boolean): void {
    prefs[s] = on;
    if (s === "route") o.onRoute?.();
    else if (isLayer(s) || isSpace(s)) showLayer(s);
    else if (s === "models") extras.setSatModels(on);
    else drawHome();
    // A layer turned on for the first time has its data to fetch.
    if (on && active && s !== "models") void (isLayer(s) || isSpace(s) || s === "route" ? refreshSlow() : ((devicesAt = s === "devices" ? 0 : devicesAt), refreshHome()));
  }

  /** The other window's menu changed a switch: follow it. Turning stays each window's own. */
  window.addEventListener("storage", (e) => {
    if (e.key !== PREFS) return;
    const now = readPrefs();
    for (const s of SWITCHES) if (now[s] !== prefs[s]) turn(s, now[s]);
    refill();
  });

  /** The group of switches that is unfolded: one at a time, so the menu stays short. */
  let group = "";

  function refill(): void {
    fillMenu();
  }

  /** Writes the menu's rows. In the home view only its own switches are there. */
  function fillMenu(): void {
    const row = (attr: string, text: string, on?: boolean): string =>
      on == null ? `<button type="button" ${attr}>${text}</button>` : `<button type="button" role="switch" aria-checked="${on}" ${attr}><span class="box"></span>${text}</button>`;
    const focused = panel.contains(document.activeElement) ? ["data-group", "data-layer"].map((a) => [a, document.activeElement!.getAttribute(a)]).find(([, v]) => v) : null;
    const groups = GROUPS.filter(([name]) => (name === "Home") === inside).map(([name, list]) => {
      const rows = list.map((l) => row(`data-layer="${l}"`, app && l === "route" ? `${LAYER_NAMES[l]} (wallpaper)` : LAYER_NAMES[l], prefs[l])).join("");
      if (inside) return `<div class="k">Show</div><div class="wp-layers">${rows}</div>`;
      const open = group === name;
      return `<button type="button" class="wp-group" data-group="${name}" aria-expanded="${open}">${name}<span class="more">${list.filter((l) => prefs[l]).length} of ${list.length}</span></button><div class="wp-layers"${open ? "" : " hidden"}>${rows}</div>`;
    });
    panel.innerHTML = `
      ${groups.join("")}
      ${inside ? "" : `<div class="sep"></div>${row("data-spin", "Turn slowly", app ? app.spinning() : prefs.spin)}${row("data-home", "Center on this PC")}`}
      ${app ? (app.wallpaper ? `<div class="sep"></div>${row("data-wallpaper", "Show on desktop", app.wallpaper.on())}` : "") : `<div class="sep"></div>${row("data-open", "Open Rig Doctor")}${row("data-off", "Turn wallpaper off")}`}`;
    // The licence asks that the cables' source is named: on the switch itself, and in the README.
    const cables = panel.querySelector<HTMLElement>('[data-layer="cables"]');
    if (cables) cables.title = "Cable data © OpenStreetMap contributors";
    if (focused) panel.querySelector<HTMLElement>(`[${focused[0]}="${focused[1]}"]`)?.focus();
  }

  function mountMenu(): void {
    fillMenu();
    handle.addEventListener("click", () => openPanel(panel.hidden));
    o.globeEl.addEventListener("mousedown", () => openPanel(false));
    window.addEventListener("mousemove", (e) => menu.classList.toggle("near", Math.hypot(window.innerWidth - e.clientX, window.innerHeight - e.clientY) < MENU_NEAR));
    document.documentElement.addEventListener("mouseleave", () => menu.classList.remove("near"));
    panel.addEventListener("click", (e) => {
      const b = (e.target as HTMLElement).closest("button");
      if (!b) return;
      const layer = b.dataset.layer as Switch | undefined;
      if (layer) {
        turn(layer, !prefs[layer]);
        savePrefs();
        // Written again for the group's count.
        fillMenu();
      } else if (b.dataset.group) {
        group = group === b.dataset.group ? "" : b.dataset.group;
        fillMenu();
      } else if ("spin" in b.dataset) {
        if (app) {
          b.setAttribute("aria-checked", String(app.spin()));
          return;
        }
        prefs.spin = globe.toggleSpin();
        b.setAttribute("aria-checked", String(prefs.spin));
        savePrefs();
      } else if ("home" in b.dataset) {
        if (home) globe.flyTo(home.lat, home.lng, HOME_ALT, 900, 16);
      } else if ("wallpaper" in b.dataset) {
        app?.wallpaper?.toggle();
      } else if ("open" in b.dataset) {
        openPanel(false);
        void call("wallpaper_open_app").catch(() => {});
      } else if ("off" in b.dataset) {
        // The backend takes the window away within a second.
        void call("wallpaper_set", { on: false }).catch(() => {});
      }
    });
  }

  mountMenu();
  drawHome();
  // A name given in the naming box shows at once.
  o.on("home-changed", () => {
    devicesAt = 0;
    if (active) void refreshHome();
  });
  // Only the app's window has a keyboard.
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || document.body.classList.contains("aside")) return;
    if (!panel.hidden) {
      openPanel(false);
      handle.focus();
    } else if (!inside) return;
    else if (!view.cancel()) leaveHome();
    // Used up here: the side panels close on Escape too. Hence also the early listener.
    e.preventDefault();
  }, true);
  // Which country the pointer is over: the land the globe draws, read again from the cache.
  void fetch("/countries.geojson")
    .then((r) => r.json())
    .then((land) => extras.setLand(land))
    .catch(() => {});

  return {
    prefs,
    locate,
    places,
    setActive,
    isActive: () => active,
    setHome(at) {
      home = at;
      if (active) void Promise.all([refresh(), refreshSlow()]);
    },
    setAside(on) {
      if (on === aside) return;
      aside = on;
      if (on) leaveHome();
      for (const s of [...LAYERS, ...SPACE_LAYERS]) showLayer(s);
    },
    refill,
  };
}
