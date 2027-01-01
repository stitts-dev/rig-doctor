// The desktop wallpaper (Windows, see src-tauri/src/wallpaper.rs): the globe, this PC, the one route
// it has really traced, drawn hop by hop, and the live world on top (world.ts): the layers, the home
// view and the menu, which the app's window shares.
//
// It works only while the desktop is showing. The backend says when (`wallpaper-active`); until
// then, and whenever a window covers the desktop again, nothing here draws, asks or waits on a
// timer. How many frames a second it draws is in perf.ts.
import "./frames";
import { createBackend } from "./backend";
import { RouteGlobe, type ArcDatum, type LabelWant, type PointDatum } from "./globe";
import { haversineKm, isPrivateIp, placeFromRdns, plausibleForRtt } from "./geo";
import type { DoneEvent, Geo, HopEvent, RdnsEvent } from "./types";
import { mountWorld, type Home } from "./world";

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

// In a plain browser (pnpm dev) this is the replay, so the wallpaper can be looked at without Windows.
const api = await createBackend();
const globe = new RouteGlobe(document.getElementById("globe")!, "dots");
globe.setPaused(true);

let home: Home | null = null;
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

const world = mountWorld({
  globe,
  globeEl: document.getElementById("globe")!,
  homeEl: document.getElementById("home")!,
  nav: document.getElementById("nav")!,
  menu: document.getElementById("menu")!,
  call: api.call,
  on: api.on,
  onTraffic: (conns, busiest) => {
    const game = conns.find((c) => /league of legends|riot/i.test(c.process) && !isPrivateIp(c.remote_ip));
    const top = busiest.find((b) => !isPrivateIp(b.g.query));
    routeTarget = game?.remote_ip ?? top?.g.query ?? null;
    routeFor = game?.process ?? [...(top?.procs ?? [])][0] ?? "";
    draw();
  },
  onSlow: traceRoute,
  onRoute: draw,
  onView: (home) => void api.call("wallpaper_view", { home }).catch(() => {}),
});

const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function draw(): void {
  if (!home) return;
  const here: PointDatum = { lat: home.lat, lng: home.lng, label: home.label, detail: "this PC", kind: "home", bright: true };
  // Live connections are the towers. The only line is the route this PC really traced.
  globe.setData(world.prefs.route ? routeArcs : [], world.prefs.route ? [here, ...routePoints] : [here], world.prefs.route ? routeWants : []);
}

// ---------- the traced route ----------

/** Starts a trace to the current target when one is due. Its hops arrive as events. */
function traceRoute(): void {
  const now = Date.now();
  if (tracing && now - tracing.at > TRACE_GIVE_UP_MS) tracing = null;
  const wait = routeTarget !== tracedTarget ? ROUTE_RETARGET_MS : ROUTE_MS;
  if (!world.prefs.route || tracing || !routeTarget || !home || (routeAt && now - routeAt < wait)) return;
  routeAt = now;
  tracedTarget = routeTarget;
  tracing = { id: `wallpaper:${routeTarget}`, target: routeTarget, who: routeFor, at: now, hops: new Map() };
  api.call("trace", { id: tracing.id, target: routeTarget, maxHops: 25 }).catch(() => (tracing = null));
}

/**
 * The finished trace as legs on the globe. A hop is placed by its router's name when that names a
 * city, else by its address, and only where its reply time allows it to be: a router that
 * answered in 5 ms is not across an ocean. Hops that can't be placed are skipped, never guessed.
 */
async function routeDone(t: NonNullable<typeof tracing>): Promise<void> {
  if (!home) return;
  const hops = [...t.hops.values()].filter((h) => h.ip && !isPrivateIp(h.ip)).sort((a, b) => a.hop - b.hop);
  await world.locate(hops.map((h) => h.ip!));
  const stops: { lat: number; lng: number; name: string; hop: number; hops: number; ms: number; net: string }[] = [];
  for (const h of hops) {
    const replies = h.rtts.filter((r): r is number => r != null);
    if (!replies.length) continue;
    const named = h.rdns ? placeFromRdns(h.rdns) : undefined;
    const g = world.places.get(h.ip!);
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

async function start(): Promise<void> {
  // First, so the mouse lines up with the picture before anyone can click it.
  await api.call("wallpaper_fit", { dpr: window.devicePixelRatio }).catch(() => {});
  // The deck's Globe key.
  api.on<boolean>("wallpaper-view", (home) => world.goHome(home));
  await api.call("wallpaper_view", { home: false }).catch(() => {});
  api.on<boolean>("wallpaper-active", (p) => world.setActive(p));
  // The app's own traces arrive here too: only the one this page asked for is kept.
  api.on<HopEvent>("trace:hop", (p) => void (tracing?.id === p.id && tracing.hops.set(p.hop, p)));
  api.on<RdnsEvent>("trace:rdns", (p) => {
    if (tracing?.id !== p.id) return;
    for (const h of tracing.hops.values()) if (h.ip === p.ip) h.rdns = p.name;
  });
  api.on<DoneEvent>("trace:done", (p) => {
    if (tracing?.id !== p.id) return;
    const t = tracing;
    setTimeout(() => {
      if (tracing === t) tracing = null;
      void routeDone(t);
    }, NAMES_WAIT_MS);
  });
  await globe.loadLand("/countries.geojson").catch(() => {});
  try {
    const [g] = await api.call<Geo[]>("geolocate", { ips: ["self"] });
    if (g?.lat != null && g.lon != null) {
      home = { lat: g.lat, lng: g.lon, label: [g.city, g.regionName].filter(Boolean).join(", ") || "Home" };
      world.setHome(home);
      globe.flyTo(home.lat, home.lng, 1.6, 0, 16);
    }
  } catch {
    // Without a location there is still a globe to turn.
  }
  if (world.prefs.spin) globe.toggleSpin();
  world.setActive(await api.call<boolean>("wallpaper_active").catch(() => false));
}

void start();
