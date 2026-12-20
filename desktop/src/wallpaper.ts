// The desktop wallpaper (Windows, see src-tauri/src/wallpaper.rs): the globe, this PC, an arc and
// a tower for every place it is talking to right now, and the layers in globe-extras.ts. A small
// menu in the top right corner, shown when the pointer comes near, turns each layer on and off.
//
// It works only while the desktop is showing. The backend says when (`wallpaper-active`); until
// then, and whenever a window covers the desktop again, nothing here draws, asks or waits on a
// timer.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { RouteGlobe, type ArcDatum, type PointDatum } from "./globe";
import { GlobeExtras, LAYERS, type Beacon, type Layer, type Spot, type Tle } from "./globe-extras";
import { LANDMARKS } from "./landmarks";
import type { Passport } from "./passport";
import { haversineKm, isPrivateIp, placeFromRdns, plausibleForRtt } from "./geo";
import { town } from "./route";
import type { Config, Conn, DoneEvent, Geo, HopEvent, RdnsEvent } from "./types";

/** How often the connections are read while the desktop is showing. */
const REFRESH_MS = 15_000;
/** Most places drawn at once, busiest first. */
const MAX_ARCS = 40;
/** The busiest few far places keep the dashed arc with a packet running along it; the rest, and every place near this PC, are hairlines. */
const LIVELY_ARCS = 2;
/** Around this PC, where every arc starts, only the busiest few places get an arc and a tower: the rest would pile up. They still count in their region's card. */
const NEAR_HOME_KM = 1300;
const NEAR_HOME_MAX = 2;
/** How often the passport and the relays are read again: they change when a trace finishes. */
const HISTORY_MS = 10 * 60_000;
/** How often the satellites' orbits are asked for. The backend keeps them a day. */
const ORBITS_MS = 6 * 3600_000;
/** The menu shows while the pointer is this close to its corner, in px. */
/** How often the route is traced again. A trace is a few seconds of pings, so it is rare. */
const ROUTE_MS = 30 * 60_000;
/** A trace that hasn't finished by now is given up on. */
const TRACE_GIVE_UP_MS = 180_000;
/** Router names are looked up as the hops come in: the last ones can land just after the trace ends. */
const NAMES_WAIT_MS = 3000;
const MENU_NEAR = 300;
const PREFS = "wallpaper.prefs";

/** The menu's switches, in order. "route" is drawn by the globe itself; the rest are globe-extras layers. */
type Switch = Layer | "route";
const SWITCHES: Switch[] = ["towers", "route", "history", "beacons", "cables", "daylight", "satellites", "regions"];
const LAYER_NAMES: Record<Switch, string> = {
  towers: "Live traffic",
  route: "Traced route",
  history: "Route history",
  beacons: "Relays and game network",
  cables: "Undersea cables",
  daylight: "Day and night",
  satellites: "Space stations",
  regions: "Region glow",
};

const globe = new RouteGlobe(document.getElementById("globe")!);
globe.setPaused(true);
const extras = new GlobeExtras(globe, document.getElementById("globe")!);

/** What the menu last set: each layer, and whether the globe turns. Kept between launches. */
const prefs: Record<Switch | "spin", boolean> = { towers: true, route: true, history: true, beacons: true, cables: true, daylight: true, satellites: true, regions: true, spin: true };
try {
  const saved = JSON.parse(localStorage.getItem(PREFS) ?? "{}") as Record<string, unknown>;
  for (const k of Object.keys(prefs) as (keyof typeof prefs)[]) if (typeof saved[k] === "boolean") prefs[k] = saved[k] as boolean;
} catch {
  // Unreadable settings: everything stays on.
}
for (const l of LAYERS) extras.setLayer(l, prefs[l]);

let home: { lat: number; lng: number; label: string } | null = null;
let timer = 0;
let historyAt = 0;
let orbitsAt = 0;
let cablesLoaded = false;
let active = false;
/** The arcs to every live place, and the legs of the traced route, drawn together. */
let liveArcs: ArcDatum[] = [];
let routeArcs: ArcDatum[] = [];
/** The address the next trace goes to: the game's when one is connected, else the busiest place. */
let routeTarget: string | null = null;
let routeAt = 0;
let tracing: { id: string; target: string; at: number; hops: Map<number, HopEvent & { rdns?: string }> } | null = null;
/** Where each address is, kept for the life of the page: an address doesn't move. */
const places = new Map<string, Geo | null>();

const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

async function locate(ips: string[]): Promise<void> {
  const missing = ips.filter((ip) => !places.has(ip));
  if (!missing.length) return;
  for (const ip of missing) places.set(ip, null);
  for (const g of await invoke<Geo[]>("geolocate", { ips: missing })) if (g.status === "success") places.set(g.query, g);
}

async function refresh(): Promise<void> {
  if (!home) return;
  try {
    const conns = await invoke<Conn[]>("list_connections");
    // One arc per place, labelled with the programs talking to it.
    const byIp = new Map<string, Set<string>>();
    for (const c of conns) byIp.set(c.remote_ip, (byIp.get(c.remote_ip) ?? new Set()).add(c.process));
    await locate([...byIp.keys()]);
    if (!active) return;
    const spots = new Map<string, { g: Geo; procs: Set<string>; n: number }>();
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
    const place = (g: Geo): string => [g.city, g.country].filter(Boolean).join(", ") || g.query;
    let near = 0;
    const drawn = new Set(busiest.filter(({ g }) => haversineKm(home!.lat, home!.lng, g.lat!, g.lon!) > NEAR_HOME_KM || near++ < NEAR_HOME_MAX));
    extras.setTowers(busiest.map((b): Spot => ({ lat: b.g.lat!, lng: b.g.lon!, n: b.n, title: b.g.city ? town(b.g.city) : b.g.query, sub: [...b.procs].slice(0, 2).join(", "), hidden: !drawn.has(b) })));
    const game = conns.find((c) => /league of legends|riot/i.test(c.process) && !isPrivateIp(c.remote_ip));
    routeTarget = game?.remote_ip ?? busiest.map((b) => b.g.query).find((ip) => !isPrivateIp(ip)) ?? null;
    let lively = 0;
    liveArcs = busiest.filter((b) => drawn.has(b)).map(({ g, procs }) => ({
        sLat: home!.lat,
        sLng: home!.lng,
        eLat: g.lat!,
        eLng: g.lon!,
        color: "#8a8a8a",
        stroke: 0,
        alt: 0,
        dash: haversineKm(home!.lat, home!.lng, g.lat!, g.lon!) > NEAR_HOME_KM && lively++ < LIVELY_ARCS,
        label: `<b>${esc(place(g))}</b><br><span class="m">${esc([...procs].slice(0, 4).join(", "))}</span>`,
      }));
    draw();
  } catch {
    // The list couldn't be read this time. The last picture stays up.
  }
}

function draw(): void {
  if (!home) return;
  const here: PointDatum = { lat: home.lat, lng: home.lng, label: home.label, detail: "this PC", kind: "home", bright: true };
  globe.setData([...liveArcs, ...(prefs.route ? routeArcs : [])], [here]);
}

// ---------- the traced route ----------

/** Starts a trace to the current target when one is due. Its hops arrive as events. */
function traceRoute(): void {
  const now = Date.now();
  if (tracing && now - tracing.at > TRACE_GIVE_UP_MS) tracing = null;
  if (!prefs.route || tracing || !routeTarget || !home || now - routeAt < ROUTE_MS) return;
  routeAt = now;
  tracing = { id: `wallpaper:${routeTarget}`, target: routeTarget, at: now, hops: new Map() };
  invoke("trace", { id: tracing.id, target: routeTarget, maxHops: 25 }).catch(() => (tracing = null));
}

/**
 * The finished trace as legs on the globe. A hop is placed by its router's name when that names a
 * city, else by its address, and only where its reply time allows it to be: a router that
 * answered in 5 ms is not across an ocean. Hops that can't be placed are skipped, never guessed.
 */
async function routeDone(t: NonNullable<typeof tracing>): Promise<void> {
  if (!home) return;
  const hops = [...t.hops.values()].filter((h) => h.ip && !isPrivateIp(h.ip)).sort((a, b) => a.hop - b.hop);
  await locate(hops.map((h) => h.ip!));
  const stops: { lat: number; lng: number; name: string; hop: number; ms: number }[] = [];
  for (const h of hops) {
    const replies = h.rtts.filter((r): r is number => r != null);
    if (!replies.length) continue;
    const named = h.rdns ? placeFromRdns(h.rdns) : undefined;
    const g = places.get(h.ip!);
    const at = named ?? (g?.lat != null && g.lon != null ? { lat: g.lat, lng: g.lon, name: [g.city, g.country].filter(Boolean).join(", ") || h.ip! } : undefined);
    if (!at || !plausibleForRtt(home.lat, home.lng, at.lat, at.lng, Math.min(...replies))) continue;
    const last = stops[stops.length - 1] ?? { lat: home.lat, lng: home.lng };
    if (Math.abs(last.lat - at.lat) < 0.15 && Math.abs(last.lng - at.lng) < 0.15) continue;
    stops.push({ ...at, hop: h.hop, ms: Math.min(...replies) });
  }
  routeArcs = stops.map((s, i): ArcDatum => {
    const from = i ? stops[i - 1] : { lat: home!.lat, lng: home!.lng, ms: 0 };
    const leg = Math.max(0, s.ms - from.ms);
    return {
      sLat: from.lat,
      sLng: from.lng,
      eLat: s.lat,
      eLng: s.lng,
      color: "#ffffff",
      stroke: 0,
      alt: 0,
      dash: false,
      ms: leg,
      label: `<b>Traced route · ${esc(s.name)}</b><br><span class="m">hop ${s.hop} · ${Math.round(s.ms)} ms from this PC</span>`,
    };
  });
  draw();
}

/** The slow-changing layers: where traced routes have been, the relays, and the satellites' orbits. */
async function refreshSlow(): Promise<void> {
  const now = Date.now();
  if (now - historyAt > HISTORY_MS) {
    historyAt = now;
    try {
      const [passport, config] = await Promise.all([invoke<Passport>("passport_read"), invoke<Config>("read_config")]);
      extras.setHistory(passport.cities.map((c) => ({ lat: c.lat, lng: c.lng, n: c.n, title: c.place })), home ?? undefined);
      // The game's public sites (reference points, not measured here), then what this PC's own traces found.
      const beacons: Beacon[] = LANDMARKS.map((l) => ({ lat: l.lat, lng: l.lng, kind: "Game network (reference)", title: l.place }));
      for (const r of passport.riot) beacons.push({ lat: r.lat, lng: r.lng, kind: "Game network entry (traced)", title: r.place });
      for (const r of config.relays) if (r.lat != null && r.lng != null) beacons.push({ lat: r.lat, lng: r.lng, kind: "Relay", title: r.name });
      extras.setBeacons(beacons, home ?? undefined);
    } catch {
      // Not read this time. What is drawn stays; it is asked for again in a while.
    }
  }
  traceRoute();
  if (prefs.cables && !cablesLoaded) {
    cablesLoaded = true;
    try {
      extras.setCables(((await (await fetch("/cables.json")).json()) as { cables: [number, number][][] }).cables, home ?? undefined);
    } catch {
      cablesLoaded = false;
    }
  }
  if (prefs.satellites && now - orbitsAt > ORBITS_MS) {
    orbitsAt = now;
    try {
      extras.setSatellites(await invoke<Tle[]>("wallpaper_satellites"));
    } catch {
      // No current orbits (offline): no satellites are drawn, and it is asked for again in a minute.
      extras.setSatellites([]);
      orbitsAt = now - ORBITS_MS + 60_000;
    }
  }
}

function setActive(on: boolean): void {
  if (on === active) return;
  active = on;
  globe.setPaused(!on);
  extras.setActive(on);
  clearInterval(timer);
  if (on) {
    const both = () => void Promise.all([refresh(), refreshSlow()]);
    both();
    timer = window.setInterval(both, REFRESH_MS);
    hintMenu();
  }
}

// ---------- the menu ----------

const menu = document.getElementById("menu")!;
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

function mountMenu(): void {
  const row = (attr: string, text: string, on?: boolean): string =>
    on == null ? `<button type="button" ${attr}>${text}</button>` : `<button type="button" role="switch" aria-checked="${on}" ${attr}><span class="box"></span>${text}</button>`;
  panel.innerHTML = `
    <button type="button" data-layers aria-expanded="false">Layers<span class="more"></span></button>
    <div class="wp-layers" data-layer-list hidden>
      ${SWITCHES.map((l) => row(`data-layer="${l}"`, LAYER_NAMES[l], prefs[l])).join("")}
    </div>
    ${row("data-spin", "Turn slowly", prefs.spin)}
    ${row("data-home", "Back to this PC")}
    <div class="sep"></div>
    ${row("data-open", "Open Rig Doctor")}
    ${row("data-off", "Turn wallpaper off")}`;
  // The licence asks that the cables' source is named: on the switch itself, and in the README.
  panel.querySelector<HTMLElement>('[data-layer="cables"]')!.title = "Cable data © OpenStreetMap contributors";
  handle.addEventListener("click", () => openPanel(panel.hidden));
  document.getElementById("globe")!.addEventListener("mousedown", () => openPanel(false));
  window.addEventListener("mousemove", (e) => menu.classList.toggle("near", Math.hypot(window.innerWidth - e.clientX, e.clientY) < MENU_NEAR));
  document.documentElement.addEventListener("mouseleave", () => menu.classList.remove("near"));
  panel.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest("button");
    if (!b) return;
    const layer = b.dataset.layer as Switch | undefined;
    if (layer) {
      prefs[layer] = !prefs[layer];
      b.setAttribute("aria-checked", String(prefs[layer]));
      if (layer === "route") draw();
      else extras.setLayer(layer, prefs[layer]);
      savePrefs();
      // A layer turned on for the first time has its data to fetch.
      if (prefs[layer]) void refreshSlow();
    } else if ("layers" in b.dataset) {
      const list = panel.querySelector<HTMLElement>("[data-layer-list]")!;
      list.hidden = !list.hidden;
      b.setAttribute("aria-expanded", String(!list.hidden));
    } else if ("spin" in b.dataset) {
      prefs.spin = globe.toggleSpin();
      b.setAttribute("aria-checked", String(prefs.spin));
      savePrefs();
    } else if ("home" in b.dataset) {
      if (home) globe.flyTo(home.lat, home.lng, 1.6, 900, 16);
    } else if ("open" in b.dataset) {
      openPanel(false);
      void invoke("wallpaper_open_app").catch(() => {});
    } else if ("off" in b.dataset) {
      // The backend takes the window away within a second.
      void invoke("wallpaper_set", { on: false }).catch(() => {});
    }
  });
}

async function start(): Promise<void> {
  // First, so the mouse lines up with the picture before anyone can click it.
  await invoke("wallpaper_fit", { dpr: window.devicePixelRatio }).catch(() => {});
  await listen<boolean>("wallpaper-active", (e) => setActive(e.payload));
  // The app's own traces arrive here too: only the one this page asked for is kept.
  await listen<HopEvent>("trace:hop", (e) => void (tracing?.id === e.payload.id && tracing.hops.set(e.payload.hop, e.payload)));
  await listen<RdnsEvent>("trace:rdns", (e) => {
    if (tracing?.id !== e.payload.id) return;
    for (const h of tracing.hops.values()) if (h.ip === e.payload.ip) h.rdns = e.payload.name;
  });
  await listen<DoneEvent>("trace:done", (e) => {
    if (tracing?.id !== e.payload.id) return;
    const t = tracing;
    setTimeout(() => {
      if (tracing === t) tracing = null;
      void routeDone(t);
    }, NAMES_WAIT_MS);
  });
  mountMenu();
  await globe.loadLand("/countries.geojson").catch(() => {});
  // The same file again (from the cache), for knowing which country the pointer is over.
  await fetch("/countries.geojson")
    .then((r) => r.json())
    .then((land) => extras.setLand(land))
    .catch(() => {});
  try {
    const [g] = await invoke<Geo[]>("geolocate", { ips: ["self"] });
    if (g?.lat != null && g.lon != null) {
      home = { lat: g.lat, lng: g.lon, label: [g.city, g.regionName].filter(Boolean).join(", ") || "Home" };
      globe.flyTo(home.lat, home.lng, 1.6, 0, 16);
    }
  } catch {
    // Without a location there is still a globe to turn.
  }
  if (prefs.spin) globe.toggleSpin();
  setActive(await invoke<boolean>("wallpaper_active").catch(() => false));
}

void start();
