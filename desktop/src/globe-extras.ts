// Extra pieces on the globe, each its own layer that can be turned off. Everything drawn is
// measured or public fact, never made up:
//   towers      a column at each place this PC is talking to right now, taller with more connections
//   history     a flat tile at each city a traced route has crossed (the passport)
//   beacons     a pin and a ring at each relay and each place a route entered the game's network
//   daylight    the side of the Earth the sun is on right now, from the clock
//   satellites  space stations where they are right now, from their published orbits
//   cables      undersea cables as charted on OpenStreetMap (public/cables.json)
//   regions     the country under the pointer lights up, with what this PC has to do with it
//
// Every layer is one or two draw calls however much it holds, and none of it answers globe.gl's
// own hover test (NO_HOVER), so the globe costs the same to point at as before.

import * as THREE from "three";
import { mergeGeometries } from "three/examples/jsm/utils/BufferGeometryUtils.js";
import ConicPolygonGeometry from "three-conic-polygon-geometry";
import GeoJsonGeometry from "three-geojson-geometry";
import { degreesLat, degreesLong, eciToGeodetic, gstime, propagate, twoline2satrec, type SatRec } from "satellite.js";
import { NO_HOVER, type RouteGlobe } from "./globe";

export const LAYERS = ["towers", "history", "beacons", "cables", "daylight", "satellites", "regions"] as const;
export type Layer = (typeof LAYERS)[number];

/** A place this PC is talking to right now. Text is plain: it is escaped before it is shown. */
export interface Spot {
  lat: number;
  lng: number;
  /** Connections open to it. */
  n: number;
  title: string;
  sub: string;
  /** Counted in its region's card but given no tower: one of many crowded round this PC. */
  hidden?: boolean;
}

/** A city a traced route has crossed, and by how many traces. */
export interface Stamp {
  lat: number;
  lng: number;
  n: number;
  title: string;
}

/** A relay, or a place a route entered the game's network. */
export interface Beacon {
  lat: number;
  lng: number;
  kind: string;
  title: string;
}

/** A satellite's published orbit: its name and the two lines of its element set. */
export interface Tle {
  name: string;
  l1: string;
  l2: string;
}

type Ring = [number, number][];
interface LandFeature {
  properties: { name: string };
  geometry: { type: "Polygon"; coordinates: Ring[] } | { type: "MultiPolygon"; coordinates: Ring[][] };
}
interface Region {
  name: string;
  polys: Ring[][];
  box: [number, number, number, number];
}

const EARTH_KM = 6371;
const TOWER_R = 0.26;
/** Places closer than this (degrees) share one tower, so a busy city region stays readable. */
const TOWER_MERGE_DEG = 5;
/** Towers drawn at most, busiest first. The rest still count in their region's card. */
const TOWER_MAX = 6;
/** Cables are left out this close (degrees) to this PC, where the towers and arcs already crowd. */
const CABLE_CLEAR_DEG = 26;
/** Round this PC, where arcs and towers already meet, the other marks are drawn at their quietest. */
const CALM_DEG = 12;
const BEACON_R = 1.6;
const BEACON_H = 3;
const SAT_MS = 1000;
const SUN_MS = 60_000;
/** The pointer is tested against the land this often: the globe turns under a still pointer. */
const HOVER_MS = 90;
/** A pointer that hasn't moved for this long has likely gone to a window: its region goes dark. */
const POINTER_STALE_MS = 8000;

const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;
const reduceMotion = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** White light added onto what is behind it. `body` sets `a`, the strength, from the varyings. */
function light(uniforms: Record<string, { value: unknown }>, body: string): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms,
    vertexShader: `
      #include <common>
      #include <logdepthbuf_pars_vertex>
      varying vec3 vDir;
      varying vec2 vUv;
      void main() {
        vDir = normalize(position);
        vUv = uv;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
        #include <logdepthbuf_vertex>
      }`,
    fragmentShader: `
      #include <logdepthbuf_pars_fragment>
      uniform float t;
      uniform vec3 sun;
      varying vec3 vDir;
      varying vec2 vUv;
      void main() {
        float a = 0.0;
        ${body}
        gl_FragColor = vec4(1.0, 1.0, 1.0, a);
        #include <logdepthbuf_fragment>
      }`,
    transparent: true,
    depthWrite: false,
    blending: THREE.AdditiveBlending,
  });
}

/** Where the sun is straight overhead at `at`, to about a degree: enough for a shadow line. */
export function subsolar(at: Date): { lat: number; lng: number } {
  const day = (Date.UTC(at.getUTCFullYear(), at.getUTCMonth(), at.getUTCDate()) - Date.UTC(at.getUTCFullYear(), 0, 0)) / 86_400_000;
  const g = ((2 * Math.PI) / 365) * (day - 81);
  // The sun runs up to 16 minutes ahead of or behind the clock over a year (the equation of time).
  const eot = 9.87 * Math.sin(2 * g) - 7.53 * Math.cos(g) - 1.5 * Math.sin(g);
  const hours = at.getUTCHours() + at.getUTCMinutes() / 60 + at.getUTCSeconds() / 3600 + eot / 60;
  const lng = ((((12 - hours) * 15 + 180) % 360) + 360) % 360 - 180;
  return { lat: -23.44 * Math.cos(((2 * Math.PI) / 365) * (day + 10)), lng };
}

function inRing(lng: number, lat: number, ring: Ring): boolean {
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [xi, yi] = ring[i];
    const [xj, yj] = ring[j];
    if (yi > lat !== yj > lat && lng < ((xj - xi) * (lat - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

const inRegion = (r: Region, lat: number, lng: number): boolean =>
  lng >= r.box[0] && lng <= r.box[1] && lat >= r.box[2] && lat <= r.box[3] && r.polys.some((p) => inRing(lng, lat, p[0]) && !p.slice(1).some((hole) => inRing(lng, lat, hole)));

export class GlobeExtras {
  private scene: THREE.Scene;
  private R: number;
  private on: Record<Layer, boolean> = { towers: true, history: true, beacons: true, cables: true, daylight: true, satellites: true, regions: true };
  private groups = {} as Record<Layer, THREE.Group>;
  private spots: Spot[] = [];
  private stamps: Stamp[] = [];
  private beacons: Beacon[] = [];
  private regions: Region[] = [];
  private sats: { name: string; rec: SatRec }[] = [];
  private satDots?: THREE.Points;
  private station?: { dot: THREE.Points; orbit: THREE.Line; rec: SatRec };
  private rings = light({ t: { value: 0 } }, "float d = length(vUv); float p = fract(t); a = step(d, 1.0) * max(smoothstep(0.1, 0.0, abs(d - p)) * (1.0 - p) * 0.8, smoothstep(0.13, 0.08, d));");
  private day = light({ sun: { value: new THREE.Vector3(1, 0, 0) } }, "a = 0.022 * smoothstep(-0.3, 0.5, dot(vDir, sun));");
  private glow = new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.05, side: THREE.DoubleSide, forceSinglePass: true, depthWrite: false });
  private card: HTMLDivElement;
  private hovered: Region | null = null;
  private mouse: { x: number; y: number } | null = null;
  private active = false;
  private raf = 0;
  private lastHover = 0;
  private lastMove = 0;
  private lastSat = 0;
  private lastSun = 0;
  private lastOrbit = 0;

  constructor(private globe: RouteGlobe, private el: HTMLElement) {
    this.scene = globe.gl.scene();
    this.R = globe.gl.getGlobeRadius();
    for (const l of LAYERS) {
      const g = new THREE.Group();
      g.name = `extra-${l}`;
      this.groups[l] = g;
      this.scene.add(g);
    }
    const shell = new THREE.Mesh(new THREE.SphereGeometry(this.R * 1.0012, 96, 48), this.day);
    this.add("daylight", shell);

    this.card = document.createElement("div");
    this.card.className = "wp-region";
    el.appendChild(this.card);
    el.addEventListener("mousemove", (e) => {
      this.mouse = { x: e.clientX, y: e.clientY };
      this.lastMove = performance.now();
    });
    el.addEventListener("mouseleave", () => (this.mouse = null));
  }

  /** Starts or stops every moving part. Stopped, nothing here runs a frame. */
  setActive(on: boolean): void {
    if (on === this.active) return;
    this.active = on;
    // One loop at most: a frame still waiting from before a quick off-and-on is dropped.
    cancelAnimationFrame(this.raf);
    if (on) this.raf = requestAnimationFrame(this.tick);
  }

  setLayer(layer: Layer, on: boolean): void {
    this.on[layer] = on;
    this.groups[layer].visible = on;
    if (layer === "regions" && !on) this.hover(null);
  }

  setTowers(spots: Spot[]): void {
    this.spots = spots;
    // Busiest first, each later place joining a tower already standing nearby. The card still lists every place.
    const towers: { lat: number; lng: number; n: number }[] = [];
    for (const s of spots.filter((x) => !x.hidden).sort((a, b) => b.n - a.n)) {
      const at = this.globe.world(s.lat, s.lng, 0);
      const near = towers.find((t) => this.globe.world(t.lat, t.lng, 0).angleTo(at) < (TOWER_MERGE_DEG * Math.PI) / 180);
      if (near) near.n += s.n;
      else towers.push({ lat: s.lat, lng: s.lng, n: s.n });
    }
    const faces: number[] = [];
    const tint: number[] = [];
    const edges: number[] = [];
    for (const s of towers.slice(0, TOWER_MAX)) {
      const h = Math.min(6, 0.8 + 1.5 * Math.log2(1 + s.n));
      const base = this.hex(s.lat, s.lng, 0.0035, TOWER_R);
      const up = this.globe.world(s.lat, s.lng, 0).normalize().multiplyScalar(h);
      const top = base.map((p) => p.clone().add(up));
      const mid = top.reduce((a, p) => a.add(p), new THREE.Vector3()).divideScalar(6);
      for (let i = 0; i < 6; i++) {
        const j = (i + 1) % 6;
        // Sides shaded by which way they face, as the server boxes are, and a lighter lid.
        const k = 0.05 + 0.03 * (i % 3);
        for (const p of [base[i], base[j], top[j], base[i], top[j], top[i]]) faces.push(p.x, p.y, p.z), tint.push(k, k, k);
        for (const p of [mid, top[i], top[j]]) faces.push(p.x, p.y, p.z), tint.push(0.09, 0.09, 0.09);
        for (const p of [top[i], top[j], base[i], top[i]]) edges.push(p.x, p.y, p.z);
      }
    }
    const mesh = new THREE.Mesh(this.buffer(faces, tint), new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide }));
    const lines = new THREE.LineSegments(this.buffer(edges), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.22 }));
    this.replace("towers", [mesh, lines]);
    this.redescribe();
  }

  setHistory(stamps: Stamp[], calm?: { lat: number; lng: number }): void {
    this.stamps = stamps;
    const hub = calm && this.globe.world(calm.lat, calm.lng, 0);
    const fill: number[] = [];
    const edges: number[] = [];
    for (const s of stamps) {
      const near = !!hub && hub.angleTo(this.globe.world(s.lat, s.lng, 0)) < (CALM_DEG * Math.PI) / 180;
      const ring = this.hex(s.lat, s.lng, 0.0042, near ? 0.5 : Math.min(1.6, 0.6 + 0.3 * Math.log2(1 + s.n)));
      const mid = this.globe.world(s.lat, s.lng, 0.0042);
      for (let i = 0; i < 6; i++) {
        const j = (i + 1) % 6;
        if (!near) for (const p of [mid, ring[i], ring[j]]) fill.push(p.x, p.y, p.z);
        for (const p of [ring[i], ring[j]]) edges.push(p.x, p.y, p.z);
      }
    }
    const mesh = new THREE.Mesh(this.buffer(fill), new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.025, side: THREE.DoubleSide, depthWrite: false }));
    const lines = new THREE.LineSegments(this.buffer(edges), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.2 }));
    this.replace("history", [mesh, lines]);
    this.redescribe();
  }

  setBeacons(beacons: Beacon[], calm?: { lat: number; lng: number }): void {
    this.beacons = beacons;
    const hub = calm && this.globe.world(calm.lat, calm.lng, 0);
    const quads: number[] = [];
    const uvs: number[] = [];
    const pins: number[] = [];
    for (const b of beacons) {
      const c = this.globe.world(b.lat, b.lng, 0.005);
      const { east, north } = this.frame(c);
      const corner = (x: number, y: number) => c.clone().addScaledVector(east, x * BEACON_R).addScaledVector(north, y * BEACON_R);
      // The pulsing ring is for sites that stand alone; near this PC the pin is enough.
      const near = !!hub && hub.angleTo(c) < (CALM_DEG * Math.PI) / 180;
      for (const [x, y] of near ? [] : [[-1, -1], [1, -1], [1, 1], [-1, -1], [1, 1], [-1, 1]]) {
        const p = corner(x, y);
        quads.push(p.x, p.y, p.z);
        uvs.push(x, y);
      }
      const tip = c.clone().add(c.clone().normalize().multiplyScalar(BEACON_H));
      pins.push(c.x, c.y, c.z, tip.x, tip.y, tip.z);
    }
    const g = this.buffer(quads);
    g.setAttribute("uv", new THREE.Float32BufferAttribute(uvs, 2));
    const lines = new THREE.LineSegments(this.buffer(pins), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.7 }));
    this.replace("beacons", [new THREE.Mesh(g, this.rings), lines]);
    this.redescribe();
  }

  /** Undersea cables, each a line of [lng, lat] points. They lie on the sea floor: dim, under everything else. */
  setCables(cables: [number, number][][], clear?: { lat: number; lng: number }): void {
    const xyz: number[] = [];
    const keepOff = clear && this.globe.world(clear.lat, clear.lng, 0).normalize();
    const r = this.R * 1.0018;
    for (const line of cables) {
      for (let i = 1; i < line.length; i++) {
        const a = this.globe.world(line[i - 1][1], line[i - 1][0], 0).normalize();
        const b = this.globe.world(line[i][1], line[i][0], 0).normalize();
        const ang = a.angleTo(b);
        // Charted points can be an ocean apart: follow the curve of the Earth between them, 2 degrees a step.
        const steps = Math.max(1, Math.ceil(ang / ((2 * Math.PI) / 180)));
        const at = (k: number) => (ang < 1e-6 ? a.clone() : a.clone().multiplyScalar(Math.sin((1 - k) * ang)).addScaledVector(b, Math.sin(k * ang)).divideScalar(Math.sin(ang))).multiplyScalar(r);
        for (let k = 0; k < steps; k++) {
          const [p, q] = [at(k / steps), at((k + 1) / steps)];
          if (keepOff && keepOff.angleTo(p) < (CABLE_CLEAR_DEG * Math.PI) / 180) continue;
          xyz.push(p.x, p.y, p.z, q.x, q.y, q.z);
        }
      }
    }
    this.replace("cables", [new THREE.LineSegments(this.buffer(xyz), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.09 }))]);
  }

  /** Orbits to follow. The first one named "ISS" gets a brighter dot and the line of its next lap. */
  setSatellites(tles: Tle[]): void {
    this.sats = [];
    for (const t of tles) {
      try {
        this.sats.push({ name: t.name.trim(), rec: twoline2satrec(t.l1, t.l2) });
      } catch {
        // An element set that doesn't parse is left out.
      }
    }
    const dots = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 2, sizeAttenuation: false, transparent: true, opacity: 0.35 }));
    const parts: THREE.Object3D[] = [dots];
    this.satDots = dots;
    const iss = this.sats.find((s) => s.name.startsWith("ISS"));
    this.station = undefined;
    if (iss) {
      const dot = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 4, sizeAttenuation: false }));
      const orbit = new THREE.Line(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.16 }));
      this.station = { dot, orbit, rec: iss.rec };
      parts.push(dot, orbit);
    }
    this.replace("satellites", parts);
    this.lastSat = this.lastOrbit = 0;
  }

  /** The land file the globe draws, for knowing which country the pointer is over. */
  setLand(land: { features: LandFeature[] }): void {
    this.regions = land.features.map((f) => {
      const polys = f.geometry.type === "Polygon" ? [f.geometry.coordinates] : f.geometry.coordinates;
      const box: Region["box"] = [180, -180, 90, -90];
      for (const p of polys)
        for (const [x, y] of p[0]) {
          box[0] = Math.min(box[0], x);
          box[1] = Math.max(box[1], x);
          box[2] = Math.min(box[2], y);
          box[3] = Math.max(box[3], y);
        }
      return { name: f.properties?.name ?? "", polys, box };
    });
  }

  private tick = (now: number): void => {
    if (!this.active) return;
    const still = reduceMotion();
    this.rings.uniforms.t.value = still ? 0.6 : now / 2600;
    this.glow.opacity = still ? 0.05 : 0.045 + 0.018 * Math.cos((now / 1800) * Math.PI * 2);
    if (now - this.lastSun > SUN_MS || !this.lastSun) {
      this.lastSun = now;
      const s = subsolar(new Date());
      (this.day.uniforms.sun.value as THREE.Vector3).copy(this.globe.world(s.lat, s.lng, 0).normalize());
    }
    if (this.on.satellites && now - this.lastSat > SAT_MS) {
      this.lastSat = now;
      this.placeSatellites(now);
    }
    if (this.on.regions && now - this.lastHover > HOVER_MS) {
      this.lastHover = now;
      this.hover(now - this.lastMove < POINTER_STALE_MS ? this.regionUnderMouse() : null);
    }
    this.raf = requestAnimationFrame(this.tick);
  };

  private satAt(rec: SatRec, at: Date): THREE.Vector3 | null {
    const p = propagate(rec, at)?.position;
    if (!p || typeof p !== "object") return null;
    const geo = eciToGeodetic(p, gstime(at));
    const v = this.globe.world(degreesLat(geo.latitude), degreesLong(geo.longitude), geo.height / EARTH_KM);
    return Number.isFinite(v.x) ? v : null;
  }

  private placeSatellites(now: number): void {
    if (!this.satDots) return;
    const at = new Date();
    const xyz: number[] = [];
    for (const s of this.sats) {
      if (s.rec === this.station?.rec) continue;
      const v = this.satAt(s.rec, at);
      if (v) xyz.push(v.x, v.y, v.z);
    }
    this.fill(this.satDots.geometry, xyz);
    if (!this.station) return;
    const here = this.satAt(this.station.rec, at);
    this.fill(this.station.dot.geometry, here ? [here.x, here.y, here.z] : []);
    if (now - this.lastOrbit < 60_000 && this.lastOrbit) return;
    this.lastOrbit = now;
    // The lap ahead: about 93 minutes, a point a minute.
    const lap: number[] = [];
    for (let m = 0; m <= 93; m++) {
      const v = this.satAt(this.station.rec, new Date(at.getTime() + m * 60_000));
      if (v) lap.push(v.x, v.y, v.z);
    }
    this.fill(this.station.orbit.geometry, lap);
  }

  private regionUnderMouse(): Region | null {
    if (!this.mouse || !this.regions.length) return null;
    const box = this.el.getBoundingClientRect();
    const ndc = new THREE.Vector2(((this.mouse.x - box.left) / box.width) * 2 - 1, 1 - ((this.mouse.y - box.top) / box.height) * 2);
    const ray = new THREE.Raycaster();
    ray.setFromCamera(ndc, this.globe.gl.camera());
    const hit = ray.ray.intersectSphere(new THREE.Sphere(new THREE.Vector3(), this.R), new THREE.Vector3());
    if (!hit) return null;
    const lat = 90 - (Math.acos(hit.y / hit.length()) * 180) / Math.PI;
    const lng = ((((90 - (Math.atan2(hit.z, hit.x) * 180) / Math.PI + 180) % 360) + 360) % 360) - 180;
    return this.regions.find((r) => inRegion(r, lat, lng)) ?? null;
  }

  /** Lights a country and says what this PC has to do with it, or puts both out (null). */
  private hover(r: Region | null): void {
    if (r === this.hovered) return;
    this.hovered = r;
    if (!r) {
      this.replace("regions", []);
      this.card.classList.remove("on");
      return;
    }
    const caps: THREE.BufferGeometry[] = [];
    const borders: THREE.BufferGeometry[] = [];
    for (const rings of r.polys) {
      caps.push(new ConicPolygonGeometry(rings, 0, this.R, false, true, false, 5));
      borders.push(new GeoJsonGeometry({ type: "Polygon", coordinates: rings }, this.R, 5));
    }
    const merged = (parts: THREE.BufferGeometry[]): THREE.BufferGeometry => {
      const m = mergeGeometries(parts.filter((p) => p.getAttribute("position")?.count)) ?? new THREE.BufferGeometry();
      for (const p of parts) p.dispose();
      return m;
    };
    const cap = new THREE.Mesh(merged(caps), this.glow);
    cap.scale.setScalar(1.0048);
    const line = merged(borders);
    // The outline twice: on the ground at full white, and lifted and faint, so the region reads as lit from under.
    const edge = new THREE.LineSegments(line, new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.65 }));
    edge.scale.setScalar(1.005);
    const halo = new THREE.LineSegments(line, new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.16 }));
    halo.scale.setScalar(1.013);
    this.replace("regions", [cap, edge, halo]);
    this.card.innerHTML = this.describe(r);
    this.card.classList.add("on");
  }

  /** New numbers while a region is lit: its card is written again. */
  private redescribe(): void {
    if (this.hovered) this.card.innerHTML = this.describe(this.hovered);
  }

  private describe(r: Region): string {
    const inside = <T extends { lat: number; lng: number }>(xs: T[]): T[] => xs.filter((x) => inRegion(r, x.lat, x.lng));
    const spots = inside(this.spots).sort((a, b) => b.n - a.n);
    const stamps = inside(this.stamps);
    const beacons = inside(this.beacons);
    // Kept short: the count, the three busiest places, and one line each for the game network and past routes.
    const rows: string[] = [];
    if (spots.length) {
      rows.push(`<div class="h">${plural(spots.reduce((n, x) => n + x.n, 0), "live connection")} to ${plural(spots.length, "place")}</div>`);
      for (const x of spots.slice(0, 3)) rows.push(`<div class="r"><span>${esc(x.title)}</span><span class="m">${esc(x.sub)}</span></div>`);
    } else rows.push(`<div class="h">No traffic from this PC right now</div>`);
    if (beacons.length) rows.push(`<div class="h">${esc([...new Set(beacons.map((x) => x.kind))].slice(0, 2).join(", "))}: ${esc(beacons.slice(0, 3).map((x) => x.title.split(",")[0]).join(", "))}</div>`);
    if (stamps.length) rows.push(`<div class="h">${plural(stamps.length, "city", "cities")} your routes have crossed</div>`);
    return `<div class="k">Region</div><div class="t">${esc(r.name)}</div>${rows.join("")}`;
  }

  /** Six points round (lat, lng) on the surface at `alt`, `r` globe units out. */
  private hex(lat: number, lng: number, alt: number, r: number): THREE.Vector3[] {
    const c = this.globe.world(lat, lng, alt);
    const { east, north } = this.frame(c);
    return Array.from({ length: 6 }, (_, i) => c.clone().addScaledVector(east, Math.cos((i * Math.PI) / 3) * r).addScaledVector(north, Math.sin((i * Math.PI) / 3) * r));
  }

  private frame(v: THREE.Vector3): { east: THREE.Vector3; north: THREE.Vector3 } {
    const n = v.clone().normalize();
    // At a pole "east" has no direction: any will do.
    const east = new THREE.Vector3(0, 1, 0).cross(n);
    if (east.lengthSq() < 1e-9) east.set(1, 0, 0);
    east.normalize();
    return { east, north: n.clone().cross(east) };
  }

  private buffer(xyz: number[], rgb?: number[]): THREE.BufferGeometry {
    const g = new THREE.BufferGeometry();
    this.fill(g, xyz);
    if (rgb) g.setAttribute("color", new THREE.Float32BufferAttribute(rgb, 3));
    return g;
  }

  private fill(g: THREE.BufferGeometry, xyz: number[]): void {
    // The satellites move every second: the same number of points goes into the buffer already there.
    const had = g.getAttribute("position") as THREE.BufferAttribute | undefined;
    if (had && had.count * 3 === xyz.length) {
      (had.array as Float32Array).set(xyz);
      had.needsUpdate = true;
      return;
    }
    g.setAttribute("position", new THREE.Float32BufferAttribute(xyz, 3));
    // Bounded by everything that orbits, so nothing is dropped as off screen while part of it shows.
    g.boundingSphere = new THREE.Sphere(new THREE.Vector3(), this.R * 2);
  }

  private add(layer: Layer, o: THREE.Object3D): void {
    o.traverse((x) => x.layers.set(NO_HOVER));
    this.groups[layer].add(o);
  }

  /** Swaps a layer's contents, freeing what it held. Materials kept on `this` are reused. */
  private replace(layer: Layer, parts: THREE.Object3D[]): void {
    const g = this.groups[layer];
    const kept = new Set<THREE.Material>([this.rings, this.day, this.glow]);
    for (const o of [...g.children] as (THREE.Mesh | THREE.LineSegments | THREE.Points)[]) {
      g.remove(o);
      o.geometry.dispose();
      const m = o.material as THREE.Material;
      if (!kept.has(m)) m.dispose();
    }
    for (const p of parts) this.add(layer, p);
  }
}
