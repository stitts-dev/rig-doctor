// The desktop wallpaper (Windows, see src-tauri/src/wallpaper.rs): the globe, this PC, and an arc
// to every place it is talking to right now.
//
// It works only while the desktop is showing. The backend says when (`wallpaper-active`); until
// then, and whenever a window covers the desktop again, nothing here draws, asks or waits on a
// timer.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { RouteGlobe, type ArcDatum, type PointDatum } from "./globe";
import type { Conn, Geo } from "./types";

/** How often the connections are read while the desktop is showing. */
const REFRESH_MS = 15_000;
/** Most places drawn at once, busiest first. */
const MAX_ARCS = 40;

const globe = new RouteGlobe(document.getElementById("globe")!);
globe.setPaused(true);

let home: { lat: number; lng: number; label: string } | null = null;
let timer = 0;
let active = false;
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
    const arcs: ArcDatum[] = [...spots.values()]
      .sort((a, b) => b.n - a.n)
      .slice(0, MAX_ARCS)
      .map(({ g, procs }) => ({
        sLat: home!.lat,
        sLng: home!.lng,
        eLat: g.lat!,
        eLng: g.lon!,
        color: "#8a8a8a",
        stroke: 0,
        alt: 0,
        dash: true,
        label: `<b>${esc([g.city, g.country].filter(Boolean).join(", ") || g.query)}</b><br><span class="m">${esc([...procs].slice(0, 4).join(", "))}</span>`,
      }));
    const here: PointDatum = { lat: home.lat, lng: home.lng, label: home.label, detail: "this PC", kind: "home", bright: true };
    globe.setData(arcs, [here]);
  } catch {
    // The list couldn't be read this time. The last picture stays up.
  }
}

function setActive(on: boolean): void {
  if (on === active) return;
  active = on;
  globe.setPaused(!on);
  clearInterval(timer);
  if (on) {
    void refresh();
    timer = window.setInterval(() => void refresh(), REFRESH_MS);
  }
}

async function start(): Promise<void> {
  // First, so the mouse lines up with the picture before anyone can click it.
  await invoke("wallpaper_fit", { dpr: window.devicePixelRatio }).catch(() => {});
  await listen<boolean>("wallpaper-active", (e) => setActive(e.payload));
  await globe.loadLand("/countries.geojson").catch(() => {});
  try {
    const [g] = await invoke<Geo[]>("geolocate", { ips: ["self"] });
    if (g?.lat != null && g.lon != null) {
      home = { lat: g.lat, lng: g.lon, label: [g.city, g.regionName].filter(Boolean).join(", ") || "Home" };
      globe.flyTo(home.lat, home.lng, 1.6, 0, 16);
    }
  } catch {
    // Without a location there is still a globe to turn.
  }
  if (!globe.toggleSpin()) globe.toggleSpin();
  setActive(await invoke<boolean>("wallpaper_active").catch(() => false));
}

void start();
