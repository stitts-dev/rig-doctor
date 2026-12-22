// The desktop wallpaper (Windows, see src-tauri/src/wallpaper.rs): the globe, this PC, a tower for
// every place it is talking to right now, the one route it has really traced, drawn hop by hop,
// and the layers in globe-extras.ts. A small
// menu in the bottom right corner, shown when the pointer comes near, turns each layer on and off.
// A badge in the bottom left says what is at this PC, and opens the home scene (home-scene.ts).
//
// It works only while the desktop is showing. The backend says when (`wallpaper-active`); until
// then, and whenever a window covers the desktop again, nothing here draws, asks or waits on a
// timer.
// 60 frames a second: smooth, and no more on a faster screen, where extra frames only cost.
// Every animation on this page (the globe, its layers, the home scene) asks for
// its frames here, so this one cap covers them all. Set before anything below asks for a frame.
const FRAME_MS = 1000 / 60;
{
  const next = window.requestAnimationFrame.bind(window);
  let last = 0;
  let id = 0;
  let queued = new Map<number, FrameRequestCallback>();
  let waiting = false;
  const run = (t: number): void => {
    // A frame comes due a little early or late: allow 4 ms, so a 60 Hz screen never skips one.
    if (t - last < FRAME_MS - 4) {
      next(run);
      return;
    }
    waiting = false;
    last = t;
    const due = queued;
    queued = new Map();
    for (const cb of due.values()) cb(t);
  };
  window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
    if (!waiting) (waiting = true), next(run);
    queued.set(++id, cb);
    return id;
  };
  window.cancelAnimationFrame = (n: number): void => void queued.delete(n);
}

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { RouteGlobe, type ArcDatum, type LabelWant, type PointDatum } from "./globe";
import { GlobeExtras, LAYERS, type Beacon, type Layer, type Spot, type Tle } from "./globe-extras";
import { HomeScene, type Agent, type Device } from "./home-scene";
import { Space, SPACE_LAYERS, type Launch, type SpaceLayer } from "./space";
import { LANDMARKS } from "./landmarks";
import type { Passport } from "./passport";
import type { SatFact } from "./sat-info";
import { haversineKm, isPrivateIp, placeFromRdns, plausibleForRtt } from "./geo";
import { town } from "./route";
import type { Config, Conn, DoneEvent, Geo, HopEvent, RdnsEvent } from "./types";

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
/** The menu shows while the pointer is this close to its corner, in px. */
/** How often the route is traced again. A trace is a few seconds of pings, so it is rare. */
const ROUTE_MS = 30 * 60_000;
/** A new target (a game just connected) is traced without waiting that long, but no sooner than this after the last trace. */
const ROUTE_RETARGET_MS = 60_000;
/** Hops this close together (km) are one stop on the map: a city's routers, not a journey. */
const SAME_STOP_KM = 60;
/** A trace that hasn't finished by now is given up on. */
const TRACE_GIVE_UP_MS = 180_000;
/** Router names are looked up as the hops come in: the last ones can land just after the trace ends. */
const NAMES_WAIT_MS = 3000;
const MENU_NEAR = 420;
// ".2": the cables now start off, so settings kept from before start over.
const PREFS = "wallpaper.prefs.2";

/** The menu's switches, in order. "route" is drawn by the globe itself, "models" is how the satellites are drawn, orbits, moon and launches are space.ts's, and the last three belong to the home scene; the rest are globe-extras layers. */
type Switch = Layer | SpaceLayer | "route" | "models" | "agents" | "devices" | "said";
const SWITCHES: Switch[] = ["towers", "route", "history", "beacons", "cables", "daylight", "satellites", "models", "orbits", "moon", "launches", "regions", "agents", "devices", "said"];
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
  devices: "Home network",
  said: "What agents said",
};

const globe = new RouteGlobe(document.getElementById("globe")!, "dots");
globe.setPaused(true);
const extras = new GlobeExtras(globe, document.getElementById("globe")!);
const space = new Space(globe, document.getElementById("globe")!);

/** What the menu last set: each layer, and whether the globe turns. Kept between launches. */
const prefs: Record<Switch | "spin", boolean> = { towers: true, route: true, history: true, beacons: true, cables: false, daylight: true, satellites: true, models: true, orbits: true, moon: true, launches: true, regions: true, agents: true, devices: true, said: true, spin: true };
try {
  const saved = JSON.parse(localStorage.getItem(PREFS) ?? "{}") as Record<string, unknown>;
  for (const k of Object.keys(prefs) as (keyof typeof prefs)[]) if (typeof saved[k] === "boolean") prefs[k] = saved[k] as boolean;
} catch {
  // Unreadable settings: everything stays on.
}
for (const l of LAYERS) extras.setLayer(l, prefs[l]);
for (const l of SPACE_LAYERS) space.setLayer(l, prefs[l]);
extras.setSatModels(prefs.models);

let home: { lat: number; lng: number; label: string } | null = null;
let timer = 0;
let historyAt = 0;
let orbitsAt = 0;
let launchesAt = 0;
let cablesLoaded = false;
let active = false;
/** What is at this PC, as last read, and the scene that shows it (made the first time it is opened). */
let agents: Agent[] = [];
let devices: Device[] = [];
let devicesAt = 0;
let scene: HomeScene | null = null;
let inside = false;
let diveTimer = 0;
/** The traced route: its legs, a node at each stop, and the labels at its stops. */
let routeArcs: ArcDatum[] = [];
let routePoints: PointDatum[] = [];
let routeWants: LabelWant[] = [];
/** The address the next trace goes to, and the program it belongs to: the game's when one is connected, else the busiest place. */
let routeTarget: string | null = null;
let routeFor = "";
let routeAt = 0;
let tracedTarget: string | null = null;
let tracing: { id: string; target: string; who: string; at: number; hops: Map<number, HopEvent & { rdns?: string }> } | null = null;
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
    let near = 0;
    const drawn = new Set(busiest.filter(({ g }) => haversineKm(home!.lat, home!.lng, g.lat!, g.lon!) > NEAR_HOME_KM || near++ < NEAR_HOME_MAX));
    extras.setTowers(busiest.map((b): Spot => ({ lat: b.g.lat!, lng: b.g.lon!, n: b.n, title: b.g.city ? town(b.g.city) : b.g.query, sub: [...b.procs].slice(0, 2).join(", "), hidden: !drawn.has(b) })));
    const game = conns.find((c) => /league of legends|riot/i.test(c.process) && !isPrivateIp(c.remote_ip));
    const top = busiest.find((b) => !isPrivateIp(b.g.query));
    routeTarget = game?.remote_ip ?? top?.g.query ?? null;
    routeFor = game?.process ?? [...(top?.procs ?? [])][0] ?? "";
    draw();
  } catch {
    // The list couldn't be read this time. The last picture stays up.
  }
}

function draw(): void {
  if (!home) return;
  const here: PointDatum = { lat: home.lat, lng: home.lng, label: home.label, detail: "this PC", kind: "home", bright: true };
  // Live connections are the towers. The only line is the route this PC really traced.
  globe.setData(prefs.route ? routeArcs : [], prefs.route ? [here, ...routePoints] : [here], prefs.route ? routeWants : []);
}

// ---------- the traced route ----------

/** Starts a trace to the current target when one is due. Its hops arrive as events. */
function traceRoute(): void {
  const now = Date.now();
  if (tracing && now - tracing.at > TRACE_GIVE_UP_MS) tracing = null;
  const wait = routeTarget !== tracedTarget ? ROUTE_RETARGET_MS : ROUTE_MS;
  if (!prefs.route || tracing || !routeTarget || !home || (routeAt && now - routeAt < wait)) return;
  routeAt = now;
  tracedTarget = routeTarget;
  tracing = { id: `wallpaper:${routeTarget}`, target: routeTarget, who: routeFor, at: now, hops: new Map() };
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
  const stops: { lat: number; lng: number; name: string; hop: number; hops: number; ms: number; net: string }[] = [];
  for (const h of hops) {
    const replies = h.rtts.filter((r): r is number => r != null);
    if (!replies.length) continue;
    const named = h.rdns ? placeFromRdns(h.rdns) : undefined;
    const g = places.get(h.ip!);
    const at = named ?? (g?.lat != null && g.lon != null ? { lat: g.lat, lng: g.lon, name: [g.city, g.country].filter(Boolean).join(", ") || h.ip! } : undefined);
    if (!at || !plausibleForRtt(home.lat, home.lng, at.lat, at.lng, Math.min(...replies))) continue;
    const ms = Math.min(...replies);
    const last = stops[stops.length - 1];
    // Still in the same city as the last stop, or not yet out of this PC's: one stop, not a zigzag of tiny legs.
    if (last && haversineKm(last.lat, last.lng, at.lat, at.lng) < SAME_STOP_KM) {
      last.hops += 1;
      last.ms = Math.max(last.ms, ms);
      continue;
    }
    if (!last && haversineKm(home.lat, home.lng, at.lat, at.lng) < SAME_STOP_KM) continue;
    stops.push({ ...at, hop: h.hop, hops: 1, ms, net: g?.isp ?? "" });
  }
  // A node at every stop, named on hover; the last one keeps its label, with how long the whole way took.
  routePoints = stops.map((s, i): PointDatum => ({
    lat: s.lat,
    lng: s.lng,
    label: s.name,
    detail: `${esc([`stop ${i + 1} of ${stops.length}`, s.hops > 1 ? `${s.hops} routers` : "", s.net].filter(Boolean).join(" · "))}<br>${Math.round(s.ms)} ms from this PC`,
    kind: "hop",
    bright: i === stops.length - 1,
  }));
  const end = stops[stops.length - 1];
  routeWants = end ? [{ p: routePoints[routePoints.length - 1], text: `${t.who ? `Route for ${t.who}` : "Traced route"} · ${end.name} · ${Math.round(end.ms)} ms`, prio: 2 }] : [];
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
      label: `<b>Traced route · ${esc(i ? stops[i - 1].name : home!.label)} to ${esc(s.name)}</b><br><span class="m">this leg ${Math.round(leg)} ms · ${Math.round(s.ms)} ms from this PC</span>`,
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
  traceRoute();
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
    void invoke<Launch[]>("wallpaper_launches").then((l) => space.setLaunches(l)).catch(() => {});
  }
  if ((prefs.satellites || prefs.orbits) && now - orbitsAt > ORBITS_MS) {
    orbitsAt = now;
    try {
      const tles = await invoke<Tle[]>("wallpaper_satellites");
      extras.setSatellites(tles);
      space.setOrbits(tles);
      // What each one is, for its card. Without it the cards go by name alone.
      void invoke<SatFact[]>("wallpaper_satcat").then((facts) => extras.setSatFacts(facts)).catch(() => {});
    } catch {
      // No current orbits (offline): no satellites are drawn, and it is asked for again in a minute.
      extras.setSatellites([]);
      space.setOrbits([]);
      orbitsAt = now - ORBITS_MS + 60_000;
    }
  }
}

// ---------- the home scene ----------

const badge = document.getElementById("badge") as HTMLButtonElement;
const count = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

/** The badge and, when it is open, the scene, from what was last read and the switches. */
function drawHome(): void {
  const waiting = agents.filter((a) => a.state === "waiting").length;
  const working = agents.filter((a) => a.state === "working").length;
  const who = !prefs.agents ? "" : waiting ? `${count(waiting, "agent")} waiting on you` : working ? `${count(working, "agent")} working` : "";
  const what = prefs.devices && devices.length ? `${count(devices.length, "device")} at home` : "";
  badge.hidden = !who && !what;
  badge.replaceChildren();
  for (const [text, cls] of [[who, waiting ? "need" : ""], [who && what ? "·" : "", "sep"], [what, ""]]) {
    if (!text) continue;
    const s = document.createElement("span");
    s.className = cls;
    s.textContent = text;
    badge.append(s);
  }
  scene?.update(agents, devices, { agents: prefs.agents, devices: prefs.devices, said: prefs.said });
  // Nothing left to show in there: back out.
  if (inside && !prefs.agents && !prefs.devices) leaveHome();
}

/** Reads the sessions, and the devices when they are due. A list that can't be read keeps its last value. */
async function refreshHome(): Promise<void> {
  const now = Date.now();
  const due = prefs.devices && now - devicesAt > DEVICES_MS;
  if (due) devicesAt = now;
  const [a, d] = await Promise.all([
    prefs.agents ? invoke<Agent[]>("home_agents", { said: prefs.said }).catch(() => null) : null,
    due ? invoke<Device[]>("home_devices").catch(() => null) : null,
  ]);
  if (a) agents = a;
  if (d) devices = d;
  if (active) drawHome();
}

/** Which of the two pictures is drawing: only ever one, and neither while the desktop is covered. */
function drawing(): void {
  globe.setPaused(!active || inside);
  extras.setActive(active && !inside);
  space.setActive(active && !inside);
  scene?.setActive(active && inside);
}

function enterHome(): void {
  if (inside) return;
  scene ??= new HomeScene(document.getElementById("home")!, leaveHome);
  inside = true;
  drawHome();
  if (home) globe.flyTo(home.lat, home.lng, 0.12, DIVE_MS, 0);
  document.body.classList.add("in");
  scene.setActive(active);
  fillMenu();
  // The globe keeps drawing until the dive is over, then rests.
  clearTimeout(diveTimer);
  diveTimer = window.setTimeout(() => inside && drawing(), DIVE_MS);
}

function leaveHome(): void {
  if (!inside) return;
  inside = false;
  drawing();
  if (home) globe.flyTo(home.lat, home.lng, 1.6, DIVE_MS, 16);
  document.body.classList.remove("in");
  fillMenu();
  // The scene keeps drawing while it fades away.
  scene?.setActive(active);
  clearTimeout(diveTimer);
  diveTimer = window.setTimeout(() => !inside && scene?.setActive(false), DIVE_MS);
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

/** Writes the menu's rows. Written again when the home scene opens or closes: its rows differ. */
function fillMenu(): void {
  const row = (attr: string, text: string, on?: boolean): string =>
    on == null ? `<button type="button" ${attr}>${text}</button>` : `<button type="button" role="switch" aria-checked="${on}" ${attr}><span class="box"></span>${text}</button>`;
  panel.innerHTML = `
    <button type="button" data-layers aria-expanded="false">Overlays<span class="more"></span></button>
    <div class="wp-layers" data-layer-list hidden>
      ${SWITCHES.map((l) => row(`data-layer="${l}"`, LAYER_NAMES[l], prefs[l])).join("")}
    </div>
    ${inside ? row("data-world", "Back to the world") : row("data-spin", "Turn slowly", prefs.spin) + row("data-home", "Back to this PC")}
    <div class="sep"></div>
    ${row("data-open", "Open Rig Doctor")}
    ${row("data-off", "Turn wallpaper off")}`;
  // The licence asks that the cables' source is named: on the switch itself, and in the README.
  panel.querySelector<HTMLElement>('[data-layer="cables"]')!.title = "Cable data © OpenStreetMap contributors";
}

function mountMenu(): void {
  fillMenu();
  badge.addEventListener("click", enterHome);
  handle.addEventListener("click", () => openPanel(panel.hidden));
  document.getElementById("globe")!.addEventListener("mousedown", () => openPanel(false));
  window.addEventListener("mousemove", (e) => menu.classList.toggle("near", Math.hypot(window.innerWidth - e.clientX, window.innerHeight - e.clientY) < MENU_NEAR));
  document.documentElement.addEventListener("mouseleave", () => menu.classList.remove("near"));
  panel.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest("button");
    if (!b) return;
    const layer = b.dataset.layer as Switch | undefined;
    if (layer) {
      prefs[layer] = !prefs[layer];
      b.setAttribute("aria-checked", String(prefs[layer]));
      if (layer === "route") draw();
      else if (isLayer(layer)) extras.setLayer(layer, prefs[layer]);
      else if (isSpace(layer)) space.setLayer(layer, prefs[layer]);
      else if (layer === "models") extras.setSatModels(prefs.models);
      else drawHome();
      savePrefs();
      // A layer turned on for the first time has its data to fetch.
      if (prefs[layer] && layer !== "models") void (isLayer(layer) || isSpace(layer) || layer === "route" ? refreshSlow() : ((devicesAt = layer === "devices" ? 0 : devicesAt), refreshHome()));
    } else if ("layers" in b.dataset) {
      const list = panel.querySelector<HTMLElement>("[data-layer-list]")!;
      list.hidden = !list.hidden;
      b.setAttribute("aria-expanded", String(!list.hidden));
    } else if ("spin" in b.dataset) {
      prefs.spin = globe.toggleSpin();
      b.setAttribute("aria-checked", String(prefs.spin));
      savePrefs();
    } else if ("world" in b.dataset) {
      leaveHome();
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
