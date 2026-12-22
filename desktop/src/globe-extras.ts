// Extra pieces on the globe, each its own layer that can be turned off. Everything drawn is
// measured or public fact, never made up:
//   towers      a needle at each place this PC is talking to right now, taller with more connections
//   history     a small faint ring at each city a traced route has crossed (the passport)
//   beacons     a small hollow diamond at each relay and each place a route entered the game's network
//   daylight    the side of the Earth the sun is on right now, from the clock
//   satellites  space stations and the brightest satellites where they are right now, from their
//               published orbits; the one under the pointer shows its whole orbit and a card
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
import { satInfo, type SatFact, type SatInfo, type Shape } from "./sat-info";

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
/** A satellite being followed, and where it is this frame (none when it is too high to show). */
interface Sat {
  name: string;
  rec: SatRec;
  /** Its number in the public catalogue, and the year it was launched. */
  id: string;
  year: number;
  /** What it is, in words. */
  info: SatInfo;
  now?: { v: THREE.Vector3; km: number; kms: number };
  /** Where it was at the last look and where it will be one look later. It is drawn between the two, so it glides. */
  from?: THREE.Vector3;
  to?: THREE.Vector3;
  /** Its trail's points at those two moments, tail first. */
  trailFrom?: Float32Array;
  trailTo?: Float32Array;
  /** The moment `to` and `trailTo` are for, so the next look can start from them instead of working them out again. */
  toAt?: number;
}

/** The corners of a box as its twelve edges, each a pair of points. x runs along the flight, y up, z to the side. */
function box(out: number[], cx: number, cy: number, cz: number, hx: number, hy: number, hz: number): void {
  const c = (i: number): number[] => [cx + (i & 1 ? hx : -hx), cy + (i & 2 ? hy : -hy), cz + (i & 4 ? hz : -hz)];
  for (const [a, b] of [[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]]) out.push(...c(a), ...c(b));
}
/** A flat solar panel: a rectangle lying level, with a line down its middle. */
function panel(out: number[], hx: number, z0: number, z1: number): void {
  out.push(-hx, 0, z0, hx, 0, z0, hx, 0, z0, hx, 0, z1, hx, 0, z1, -hx, 0, z1, -hx, 0, z1, -hx, 0, z0, 0, 0, z0, 0, 0, z1);
}
/** The line models satellites are drawn as, far larger than life, and each one's size in the globe's units. */
const MODELS: Record<Shape, { pts: Float32Array; size: number }> = (() => {
  const satellite: number[] = [];
  box(satellite, 0, 0, 0, 0.35, 0.22, 0.22);
  for (const side of [1, -1]) {
    satellite.push(0, 0, 0.22 * side, 0, 0, 0.42 * side);
    panel(satellite, 0.2, 0.42 * side, 1.3 * side);
  }
  // A spent stage: a six-sided tube lying along its flight.
  const stage: number[] = [];
  for (let i = 0; i < 6; i++) {
    const [y0, z0, y1, z1] = [i, i + 1].flatMap((n) => [Math.cos((n / 6) * Math.PI * 2) * 0.22, Math.sin((n / 6) * Math.PI * 2) * 0.22]);
    stage.push(-0.6, y0, z0, -0.6, y1, z1, 0.6, y0, z0, 0.6, y1, z1, -0.6, y0, z0, 0.6, y0, z0);
  }
  const debris = [0.3, 0, 0, -0.15, 0.26, 0, 0.3, 0, 0, -0.15, -0.13, 0.22, 0.3, 0, 0, -0.15, -0.13, -0.22, -0.15, 0.26, 0, -0.15, -0.13, 0.22, -0.15, -0.13, 0.22, -0.15, -0.13, -0.22, -0.15, -0.13, -0.22, -0.15, 0.26, 0];
  // A station: modules along the flight, a long truss across, and four pairs of panels on it.
  const station: number[] = [];
  box(station, 0, 0, 0, 0.9, 0.12, 0.12);
  box(station, 0, 0, 0, 0.05, 0.05, 1.8);
  for (const z of [-1.6, -1.1, 1.1, 1.6]) panel(station, 0.75, z - 0.17, z + 0.17);
  return {
    satellite: { pts: new Float32Array(satellite), size: 1.4 },
    stage: { pts: new Float32Array(stage), size: 1.4 },
    debris: { pts: new Float32Array(debris), size: 1.1 },
    station: { pts: new Float32Array(station), size: 2.1 },
  };
})();
/** The picked satellite's model is drawn this many times larger again. */
const MODEL_GROW = 1.8;
interface Region {
  name: string;
  polys: Ring[][];
  box: [number, number, number, number];
}

const EARTH_KM = 6371;
/** Places closer than this (degrees) share one tower, so a busy city region stays readable. */
const TOWER_MERGE_DEG = 5;
/** Towers drawn at most, busiest first. The rest still count in their region's card. */
const TOWER_MAX = 6;
/** Cables are left out this close (degrees) to this PC, where the towers and arcs already crowd. */
const CABLE_CLEAR_DEG = 26;
const SAT_MS = 1000;
/** Minutes of orbit drawn behind each satellite, in this many pieces, fading out toward the tail. */
const TRAIL_MIN = 1.5;
const TRAIL_STEPS = 6;
/** The picked satellite's trail is this many times longer. */
const TRAIL_FOCUS = 4;
/** How long a lit region or a picked satellite takes to come up and to go out. */
const FADE_MS = 450;
/** Satellites higher than this (km) would sit out past the camera: they are left out. */
const SAT_MAX_KM = 2000;
/** The pointer picks the satellite within this many px of it. */
const SAT_PICK_PX = 18;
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

/** A small mark that keeps its size on screen at any zoom: a dot, a ring or a hollow diamond, `px` across. */
function mark(shape: "dot" | "ring" | "diamond", px: number, opacity: number): THREE.PointsMaterial {
  const S = 64;
  const c = document.createElement("canvas");
  c.width = c.height = S;
  const x = c.getContext("2d")!;
  x.fillStyle = x.strokeStyle = "#fff";
  // A stroke of about 1.2 px on screen, whatever the mark's size.
  x.lineWidth = (1.2 / px) * S;
  const r = S / 2 - x.lineWidth;
  x.beginPath();
  if (shape === "diamond") {
    x.moveTo(S / 2, S / 2 - r);
    x.lineTo(S / 2 + r, S / 2);
    x.lineTo(S / 2, S / 2 + r);
    x.lineTo(S / 2 - r, S / 2);
    x.closePath();
  } else x.arc(S / 2, S / 2, r, 0, Math.PI * 2);
  if (shape === "dot") x.fill();
  else x.stroke();
  return new THREE.PointsMaterial({ color: 0xffffff, map: new THREE.CanvasTexture(c), size: px, sizeAttenuation: false, transparent: true, opacity, depthWrite: false });
}

export class GlobeExtras {
  private scene: THREE.Scene;
  private R: number;
  private on: Record<Layer, boolean> = { towers: true, history: true, beacons: true, cables: true, daylight: true, satellites: true, regions: true };
  private groups = {} as Record<Layer, THREE.Group>;
  private spots: Spot[] = [];
  private stamps: Stamp[] = [];
  private beacons: Beacon[] = [];
  private regions: Region[] = [];
  private sats: Sat[] = [];
  private hoveredSat: Sat | null = null;
  private focus?: { dot: THREE.Points; model: THREE.LineSegments; orbit: THREE.Line; trail: THREE.Line };
  /** The picked satellite's long trail at the last look and one look later, tail first. */
  private focusFrom?: Float32Array;
  private focusTo?: Float32Array;
  /** The satellites low enough to draw, as of the last look. */
  private shown: Sat[] = [];
  private satModels?: THREE.LineSegments;
  /** Drawn as line models (true) or as dots. */
  private models = true;
  private facts = new Map<number, SatFact>();
  private satDots?: THREE.Points;
  private satTrails?: THREE.LineSegments;
  private station?: { dot: THREE.Points; orbit: THREE.Line; sat: Sat };
  private marks = { tower: mark("dot", 5, 1), history: mark("ring", 6, 0.35), beacon: mark("diamond", 9, 0.6) };
  private day = light({ sun: { value: new THREE.Vector3(1, 0, 0) } }, "a = 0.05 * smoothstep(-0.3, 0.5, dot(vDir, sun));");
  private glow = new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.09, side: THREE.DoubleSide, forceSinglePass: true, depthWrite: false });
  private card: HTMLDivElement;
  private satCard: HTMLDivElement;
  private hovered: Region | null = null;
  private mouse: { x: number; y: number } | null = null;
  private active = false;
  private raf = 0;
  private lastHover = 0;
  private lastMove = 0;
  private lastSat = 0;
  /** The moment the last look at the satellites was for. */
  private lookAt = 0;
  private lastSun = 0;
  private lastOrbit = 0;
  private lastTick = 0;
  private tmp = [new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3()];
  /** How lit the hovered region and the picked satellite are (0 to 1), and where each is heading. */
  private regionFade = 0;
  private regionWant = 0;
  private regionMats: { m: THREE.Material; base: number }[] = [];
  private satFade = 0;
  private satWant = 0;

  constructor(private globe: RouteGlobe, private el: HTMLElement) {
    this.scene = globe.gl.scene();
    this.R = globe.gl.getGlobeRadius();
    for (const l of LAYERS) {
      const g = new THREE.Group();
      g.name = `extra-${l}`;
      this.groups[l] = g;
      this.scene.add(g);
    }
    // Not tested for depth: the shell lies so close over the globe that the two would fight in dark
    // patches. Only its near side is drawn, first of all, so it still sits under everything else.
    this.day.depthTest = false;
    const shell = new THREE.Mesh(new THREE.SphereGeometry(this.R * 1.0012, 96, 48), this.day);
    shell.renderOrder = -1;
    this.add("daylight", shell);

    this.card = document.createElement("div");
    this.card.className = "wp-region";
    el.appendChild(this.card);
    this.satCard = document.createElement("div");
    this.satCard.className = "wp-sat";
    el.appendChild(this.satCard);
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
    // A needle, thin as the route's line, with a dot on top.
    const needles: number[] = [];
    const tips: number[] = [];
    for (const s of towers.slice(0, TOWER_MAX)) {
      const h = Math.min(6, 0.8 + 1.5 * Math.log2(1 + s.n));
      const foot = this.globe.world(s.lat, s.lng, 0.0035);
      const tip = foot.clone().addScaledVector(foot.clone().normalize(), h);
      needles.push(foot.x, foot.y, foot.z, tip.x, tip.y, tip.z);
      tips.push(tip.x, tip.y, tip.z);
    }
    const lines = new THREE.LineSegments(this.buffer(needles), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.7 }));
    this.replace("towers", [lines, new THREE.Points(this.buffer(tips), this.marks.tower)]);
    this.redescribe();
  }

  setHistory(stamps: Stamp[]): void {
    this.stamps = stamps;
    this.replace("history", [new THREE.Points(this.buffer(this.onGround(stamps)), this.marks.history)]);
    this.redescribe();
  }

  setBeacons(beacons: Beacon[]): void {
    this.beacons = beacons;
    this.replace("beacons", [new THREE.Points(this.buffer(this.onGround(beacons)), this.marks.beacon)]);
    this.redescribe();
  }

  private onGround(places: { lat: number; lng: number }[]): number[] {
    return places.flatMap((p) => this.globe.world(p.lat, p.lng, 0.005).toArray());
  }

  /** Undersea cables, each a line of [lng, lat] points. They lie on the sea floor: dim, under everything else. Call after setLand, which says where the sea is. */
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
          // The chart joins some cables across land, and thinning its points cuts corners over it: a stretch whose middle is on land is not sea floor.
          const mid = this.latLng(p.clone().add(q));
          if (this.regions.some((reg) => inRegion(reg, mid.lat, mid.lng))) continue;
          xyz.push(p.x, p.y, p.z, q.x, q.y, q.z);
        }
      }
    }
    this.replace("cables", [new THREE.LineSegments(this.buffer(xyz), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.24 }))]);
  }

  /** Orbits to follow. The first one named "ISS" also gets the line of its next lap. */
  setSatellites(tles: Tle[]): void {
    this.sats = [];
    this.shown = [];
    const seen = new Set<string>();
    for (const t of tles) {
      // The same satellite can be in two of the catalogue's groups: its number is in columns 3 to 7.
      const id = t.l1.slice(2, 7);
      if (seen.has(id)) continue;
      seen.add(id);
      try {
        // Columns 10 and 11 are the launch year's last two digits; the first launch was in 1957.
        const yy = Number(t.l1.slice(9, 11));
        const name = t.name.trim();
        this.sats.push({ name, rec: twoline2satrec(t.l1, t.l2), id: id.trim(), year: yy >= 57 ? 1900 + yy : 2000 + yy, info: satInfo(name, this.facts.get(Number(id))) });
      } catch {
        // An element set that doesn't parse is left out.
      }
    }
    const white = (opacity: number): THREE.LineBasicMaterial => new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity });
    const fading = (opacity: number): THREE.LineBasicMaterial => new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity, vertexColors: true, blending: THREE.AdditiveBlending, depthWrite: false });
    const dots = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 3, sizeAttenuation: false, transparent: true, opacity: 0.8 }));
    const models = new THREE.LineSegments(new THREE.BufferGeometry(), white(0.75));
    // Behind each one, the stretch of orbit it has just flown, fading out toward the tail.
    const trails = new THREE.LineSegments(new THREE.BufferGeometry(), fading(0.4));
    // The satellite under the pointer: brighter and larger, with its whole orbit and a longer trail.
    this.focus = {
      dot: new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 8, sizeAttenuation: false, transparent: true, opacity: 0 })),
      model: new THREE.LineSegments(new THREE.BufferGeometry(), white(0)),
      orbit: new THREE.Line(new THREE.BufferGeometry(), white(0)),
      trail: new THREE.Line(new THREE.BufferGeometry(), fading(0)),
    };
    const parts: THREE.Object3D[] = [dots, models, trails, this.focus.dot, this.focus.model, this.focus.orbit, this.focus.trail];
    this.satDots = dots;
    this.satModels = models;
    this.satTrails = trails;
    const iss = this.sats.find((s) => s.name.startsWith("ISS"));
    this.station = undefined;
    if (iss) {
      const dot = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 7, sizeAttenuation: false }));
      const orbit = new THREE.Line(new THREE.BufferGeometry(), white(0.32));
      this.station = { dot, orbit, sat: iss };
      parts.push(dot, orbit);
    }
    this.replace("satellites", parts);
    this.hoveredSat = null;
    this.satFade = this.satWant = 0;
    this.satCard.classList.remove("on");
    this.lastSat = this.lastOrbit = 0;
  }

  /** What the public catalogue says each satellite is. Without it their cards go by name alone. */
  setSatFacts(facts: SatFact[]): void {
    this.facts = new Map(facts.map((f) => [f.id, f]));
    for (const s of this.sats) s.info = satInfo(s.name, this.facts.get(Number(s.id)));
  }

  /** Draws the satellites as line models (true) or as dots. */
  setSatModels(on: boolean): void {
    this.models = on;
    // Whatever is picked lets go, and the next frame takes a fresh look with the other buffers.
    this.hoveredSat = null;
    this.satFade = this.satWant = 0;
    this.satCard.classList.remove("on");
    if (this.focus) for (const o of [this.focus.dot, this.focus.model, this.focus.orbit, this.focus.trail]) this.fill(o.geometry, []);
    this.lastSat = 0;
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
    // What the pointer lit comes up and goes out slowly.
    const step = still ? 1 : Math.min(100, now - this.lastTick || 16) / FADE_MS;
    this.lastTick = now;
    const toward = (have: number, want: number): number => (want > have ? Math.min(want, have + step) : Math.max(want, have - step));
    const soft = (x: number): number => x * x * (3 - 2 * x);
    this.regionFade = toward(this.regionFade, this.regionWant);
    const lit = soft(this.regionFade);
    this.glow.opacity = (still ? 0.09 : 0.08 + 0.03 * Math.cos((now / 1800) * Math.PI * 2)) * lit;
    for (const { m, base } of this.regionMats) m.opacity = base * lit;
    if (this.hovered && !this.regionWant && !this.regionFade) {
      this.hovered = null;
      this.regionMats = [];
      this.replace("regions", []);
    }
    this.satFade = toward(this.satFade, this.satWant);
    if (this.focus) {
      const picked = soft(this.satFade);
      (this.focus.dot.material as THREE.Material).opacity = picked;
      (this.focus.model.material as THREE.Material).opacity = picked;
      (this.focus.orbit.material as THREE.Material).opacity = 0.55 * picked;
      (this.focus.trail.material as THREE.Material).opacity = picked;
      if (this.hoveredSat && !this.satWant && !this.satFade) {
        this.hoveredSat = null;
        for (const o of [this.focus.dot, this.focus.model, this.focus.orbit, this.focus.trail]) this.fill(o.geometry, []);
      }
    }
    if (now - this.lastSun > SUN_MS || !this.lastSun) {
      this.lastSun = now;
      const s = subsolar(new Date());
      (this.day.uniforms.sun.value as THREE.Vector3).copy(this.globe.world(s.lat, s.lng, 0).normalize());
    }
    if (this.on.satellites) {
      if (now - this.lastSat > SAT_MS || !this.lastSat) {
        this.lastSat = now;
        this.placeSatellites(now);
      }
      // Every frame, each one a little further along: they glide between looks, never jump.
      this.moveSatellites(still ? 0 : (now - this.lastSat) / SAT_MS);
    }
    if (this.on.regions && now - this.lastHover > HOVER_MS) {
      this.lastHover = now;
      const fresh = now - this.lastMove < POINTER_STALE_MS;
      // A satellite under the pointer comes before the country behind it.
      const sat = fresh && this.on.satellites ? this.satUnderMouse() : null;
      this.hover(fresh && !sat ? this.regionUnderMouse() : null);
      this.hoverSat(sat);
    }
    this.placeSatCard();
    this.raf = requestAnimationFrame(this.tick);
  };

  /** Where a satellite is at `at`, how high (km) and how fast (km/s). */
  private satState(rec: SatRec, at: Date): { v: THREE.Vector3; km: number; kms: number } | null {
    const s = propagate(rec, at);
    const p = s?.position;
    if (!p || typeof p !== "object") return null;
    const geo = eciToGeodetic(p, gstime(at));
    const v = this.globe.world(degreesLat(geo.latitude), degreesLong(geo.longitude), geo.height / EARTH_KM);
    const vel = s.velocity;
    const kms = vel && typeof vel === "object" ? Math.hypot(vel.x, vel.y, vel.z) : 0;
    return Number.isFinite(v.x) ? { v, km: geo.height, kms } : null;
  }

  private satAt(rec: SatRec, at: Date): THREE.Vector3 | null {
    return this.satState(rec, at)?.v ?? null;
  }

  /** A stretch of orbit ending at `t`: `steps` pieces over `min` minutes, tail first. None if any point can't be found. */
  private trailAt(rec: SatRec, t: number, steps: number, min: number): Float32Array | undefined {
    const out = new Float32Array((steps + 1) * 3);
    for (let i = 0; i <= steps; i++) {
      const v = this.satAt(rec, new Date(t - (1 - i / steps) * min * 60_000));
      if (!v) return undefined;
      out.set([v.x, v.y, v.z], i * 3);
    }
    return out;
  }

  /**
   * One look, once a second: where every satellite is now and where it will be a second on.
   * `moveSatellites` draws them between the two, frame by frame.
   */
  private placeSatellites(now: number): void {
    if (!this.satDots || !this.satModels || !this.satTrails) return;
    // Looks a whole second apart, so this look's start is the last look's end and need not be worked out again.
    const real = Date.now();
    const at = this.lookAt && Math.abs(this.lookAt + SAT_MS - real) < SAT_MS / 2 ? this.lookAt + SAT_MS : real;
    this.lookAt = at;
    this.shown = [];
    for (const s of this.sats) {
      const st = this.satState(s.rec, new Date(at));
      if (!st || st.km >= SAT_MAX_KM) {
        s.now = undefined;
        s.toAt = undefined;
        continue;
      }
      const again = s.toAt === at;
      s.from = st.v;
      s.to = this.satAt(s.rec, new Date(at + SAT_MS)) ?? st.v;
      s.now = { v: s.now?.v ?? st.v.clone(), km: st.km, kms: st.kms };
      const from = again && s.trailTo ? s.trailTo : this.trailAt(s.rec, at, TRAIL_STEPS, TRAIL_MIN);
      const to = this.trailAt(s.rec, at + SAT_MS, TRAIL_STEPS, TRAIL_MIN);
      s.toAt = to ? at + SAT_MS : undefined;
      s.trailFrom = from && to ? from : undefined;
      s.trailTo = from && to ? to : undefined;
      this.shown.push(s);
    }
    // The buffers at their sizes for this look. `moveSatellites` writes into them.
    const zeros = (n: number): number[] => new Array<number>(n).fill(0);
    const station = this.station?.sat;
    this.fill(this.satDots.geometry, zeros(this.models ? 0 : this.shown.filter((s) => s !== station).length * 3));
    this.fill(this.satModels.geometry, zeros(this.models ? this.shown.reduce((n, s) => n + MODELS[s.info.shape].pts.length, 0) : 0));
    if (station) this.fill(this.station!.dot.geometry, zeros(!this.models && station.now ? 3 : 0));
    this.fill(this.satTrails.geometry, zeros(this.shown.length * TRAIL_STEPS * 6));
    const shade: number[] = [];
    for (let n = 0; n < this.shown.length; n++)
      for (let i = 1; i <= TRAIL_STEPS; i++) {
        // From the tail (dark) up to the satellite (lit).
        const a = ((i - 1) / TRAIL_STEPS) ** 2;
        const b = (i / TRAIL_STEPS) ** 2;
        shade.push(a, a, a, b, b, b);
      }
    this.tint(this.satTrails.geometry, shade);
    if (this.hoveredSat?.now) {
      this.satCard.innerHTML = this.describeSat(this.hoveredSat);
      this.trailFocus(at);
    }
    if (!station) return;
    if (now - this.lastOrbit < 60_000 && this.lastOrbit) return;
    this.lastOrbit = now;
    // The lap ahead: about 93 minutes, a point a minute.
    const lap: number[] = [];
    for (let m = 0; m <= 93; m++) {
      const v = this.satAt(station.rec, new Date(at + m * 60_000));
      if (v) lap.push(v.x, v.y, v.z);
    }
    this.fill(this.station!.orbit.geometry, lap);
  }

  /** Writes a satellite's model where it is, nose along its flight and panels level with the ground below. */
  private writeModel(out: Float32Array, o: number, s: Sat, grow: number): number {
    const { pts, size } = MODELS[s.info.shape];
    const v = s.now!.v;
    const up = this.tmp[0].copy(v).normalize();
    const fwd = this.tmp[1].copy(s.to!).sub(s.from!);
    const side = this.tmp[2].crossVectors(fwd, up);
    // Not moving across the sky (it can't be told which way it faces): any level direction will do.
    if (side.lengthSq() < 1e-12) side.set(up.y, -up.x, 0);
    side.normalize();
    fwd.crossVectors(up, side);
    const k = size * grow;
    for (let i = 0; i < pts.length; i += 3) {
      const [x, y, z] = [pts[i] * k, pts[i + 1] * k, pts[i + 2] * k];
      out[o++] = v.x + x * fwd.x + y * up.x + z * side.x;
      out[o++] = v.y + x * fwd.y + y * up.y + z * side.y;
      out[o++] = v.z + x * fwd.z + y * up.z + z * side.z;
    }
    return o;
  }

  /** One frame: every satellite `k` of the way from its last look to its next (0 to 1, a little over if a look runs late). */
  private moveSatellites(k: number): void {
    if (!this.satDots || !this.satModels || !this.satTrails) return;
    k = Math.min(k, 1.5);
    const array = (g: THREE.BufferGeometry): Float32Array => {
      const a = g.getAttribute("position") as THREE.BufferAttribute;
      a.needsUpdate = true;
      return a.array as Float32Array;
    };
    const dots = array(this.satDots.geometry);
    const models = array(this.satModels.geometry);
    const trails = array(this.satTrails.geometry);
    const station = this.station?.sat;
    let d = 0;
    let m = 0;
    let t = 0;
    for (const s of this.shown) {
      const v = s.now!.v.lerpVectors(s.from!, s.to!, k);
      if (this.models) m = this.writeModel(models, m, s, 1);
      else if (s !== station) (dots[d++] = v.x), (dots[d++] = v.y), (dots[d++] = v.z);
      for (let i = 1; i <= TRAIL_STEPS; i++)
        for (const p of [i - 1, i])
          for (let c = 0; c < 3; c++) {
            const [a, b] = s.trailFrom ? [s.trailFrom[p * 3 + c], s.trailTo![p * 3 + c]] : [v.getComponent(c), v.getComponent(c)];
            trails[t++] = a + (b - a) * k;
          }
    }
    if (station?.now && !this.models) array(this.station!.dot.geometry).set([station.now.v.x, station.now.v.y, station.now.v.z]);
    const held = this.hoveredSat;
    if (!held?.now || !this.focus) return;
    if (this.models) this.writeModel(array(this.focus.model.geometry), 0, held, MODEL_GROW);
    else array(this.focus.dot.geometry).set([held.now.v.x, held.now.v.y, held.now.v.z]);
    if (this.focusFrom && this.focusTo) {
      const trail = array(this.focus.trail.geometry);
      for (let i = 0; i < trail.length; i++) trail[i] = this.focusFrom[i] + (this.focusTo[i] - this.focusFrom[i]) * k;
    }
  }

  /** The satellite nearest the pointer on screen, if one is close and not behind the Earth. */
  private satUnderMouse(): Sat | null {
    if (!this.mouse) return null;
    const box = this.el.getBoundingClientRect();
    const cam = this.globe.gl.camera();
    const earth = new THREE.Sphere(new THREE.Vector3(), this.R);
    let best: Sat | null = null;
    let bestPx = SAT_PICK_PX;
    for (const s of this.sats) {
      if (!s.now) continue;
      const p = s.now.v.clone().project(cam);
      if (p.z > 1) continue;
      const px = Math.hypot(box.left + ((p.x + 1) / 2) * box.width - this.mouse.x, box.top + ((1 - p.y) / 2) * box.height - this.mouse.y);
      if (px >= bestPx) continue;
      const to = s.now.v.clone().sub(cam.position);
      const hit = new THREE.Ray(cam.position, to.clone().normalize()).intersectSphere(earth, new THREE.Vector3());
      if (hit && hit.distanceTo(cam.position) < to.length()) continue;
      best = s;
      bestPx = px;
    }
    return best;
  }

  /** Marks a satellite and says what it is, or lets it go (null). */
  private hoverSat(s: Sat | null): void {
    if (!this.focus) return;
    if (!s?.now) {
      // Let go: it fades out where it is, and `tick` clears it once dark.
      if (this.satWant) this.satCard.classList.remove("on");
      this.satWant = 0;
      return;
    }
    if (s === this.hoveredSat) {
      if (!this.satWant) this.satCard.classList.add("on");
      this.satWant = 1;
      return;
    }
    this.hoveredSat = s;
    this.satWant = 1;
    this.satFade = 0;
    const lapMin = (2 * Math.PI) / s.rec.no;
    const lap: number[] = [];
    for (let i = 0; i <= 120; i++) {
      const v = this.satAt(s.rec, new Date(Date.now() + (i / 120) * lapMin * 60_000));
      if (v) lap.push(v.x, v.y, v.z);
    }
    this.fill(this.focus.dot.geometry, this.models ? [] : [s.now.v.x, s.now.v.y, s.now.v.z]);
    this.fill(this.focus.model.geometry, this.models ? new Array<number>(MODELS[s.info.shape].pts.length).fill(0) : []);
    this.fill(this.focus.orbit.geometry, lap);
    // As of the last look, so it glides in step with the rest.
    this.trailFocus(Date.now() - (performance.now() - this.lastSat));
    this.satCard.innerHTML = this.describeSat(s);
    this.placeSatCard();
    this.satCard.classList.add("on");
  }

  /** The stretch the picked satellite has just flown, at full white by the satellite and fading out behind: the brightest line among them. */
  private trailFocus(at: number): void {
    const s = this.hoveredSat;
    if (!s || !this.focus) return;
    const steps = TRAIL_STEPS * TRAIL_FOCUS;
    this.focusFrom = this.trailAt(s.rec, at, steps, TRAIL_MIN * TRAIL_FOCUS);
    this.focusTo = this.trailAt(s.rec, at + SAT_MS, steps, TRAIL_MIN * TRAIL_FOCUS);
    if (!this.focusFrom || !this.focusTo) {
      this.focusFrom = this.focusTo = undefined;
      this.fill(this.focus.trail.geometry, []);
      return;
    }
    this.fill(this.focus.trail.geometry, [...this.focusFrom]);
    this.tint(this.focus.trail.geometry, Array.from({ length: steps + 1 }, (_, i) => (i / steps) ** 2).flatMap((k) => [k, k, k]));
  }

  /** What a satellite is, in plain words, and where it is this second. */
  private describeSat(s: Sat): string {
    if (!s.now) return "";
    const { lat, lng } = this.latLng(s.now.v);
    const over = this.regions.find((r) => inRegion(r, lat, lng))?.name ?? "open sea";
    const at = `${Math.abs(lat).toFixed(1)}°${lat < 0 ? "S" : "N"} ${Math.abs(lng).toFixed(1)}°${lng < 0 ? "W" : "E"}`;
    const row = (k: string, v: string): string => `<div class="r"><span class="m">${k}</span><span>${esc(v)}</span></div>`;
    const i = s.info;
    return (
      `<div class="k">${esc(i.kind)}</div><div class="t">${esc(s.name)}</div><div class="d">${esc(i.what)}</div>` +
      (i.owner ? row("From", i.owner) : "") +
      row("Launched", [String(s.year), i.site].filter(Boolean).join(" · ")) +
      (i.status ? row("Status", i.status) : "") +
      row("Height", `${Math.round(s.now.km).toLocaleString()} km up`) +
      // `no` is the orbit's turn rate in radians a minute.
      row("Speed", `${Math.round(s.now.kms * 3600).toLocaleString()} km/h, a lap every ${Math.round((2 * Math.PI) / s.rec.no)} min`) +
      row("Over", `${over} · ${at}`)
    );
  }

  /** Keeps the card beside its satellite as both move: to the right, or to the left near the screen's edge. */
  private placeSatCard(): void {
    const v = this.hoveredSat?.now?.v;
    if (!v) return;
    const box = this.el.getBoundingClientRect();
    const p = v.clone().project(this.globe.gl.camera());
    const x = box.left + ((p.x + 1) / 2) * box.width;
    const y = box.top + ((1 - p.y) / 2) * box.height;
    const left = x > box.right - 400;
    this.satCard.style.transform = `translate(${Math.round(x + (left ? -18 : 18))}px, ${Math.round(y)}px) translate(${left ? "-100%" : "0"}, -50%)`;
  }

  private regionUnderMouse(): Region | null {
    if (!this.mouse || !this.regions.length) return null;
    const box = this.el.getBoundingClientRect();
    const ndc = new THREE.Vector2(((this.mouse.x - box.left) / box.width) * 2 - 1, 1 - ((this.mouse.y - box.top) / box.height) * 2);
    const ray = new THREE.Raycaster();
    ray.setFromCamera(ndc, this.globe.gl.camera());
    const hit = ray.ray.intersectSphere(new THREE.Sphere(new THREE.Vector3(), this.R), new THREE.Vector3());
    if (!hit) return null;
    const { lat, lng } = this.latLng(hit);
    return this.regions.find((r) => inRegion(r, lat, lng)) ?? null;
  }

  /** The latitude and longitude under a point in the globe's space. */
  private latLng(v: THREE.Vector3): { lat: number; lng: number } {
    const lat = 90 - (Math.acos(v.y / v.length()) * 180) / Math.PI;
    const lng = ((((90 - (Math.atan2(v.z, v.x) * 180) / Math.PI + 180) % 360) + 360) % 360) - 180;
    return { lat, lng };
  }

  /** Lights a country and says what this PC has to do with it, or puts both out (null). */
  private hover(r: Region | null): void {
    if (!r) {
      // Left: it fades out, and `tick` takes it away once dark.
      if (this.regionWant) this.card.classList.remove("on");
      this.regionWant = 0;
      return;
    }
    if (r === this.hovered) {
      if (!this.regionWant) this.card.classList.add("on");
      this.regionWant = 1;
      return;
    }
    this.hovered = r;
    this.regionWant = 1;
    this.regionFade = 0;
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
    cap.scale.setScalar(1.0034);
    const line = merged(borders);
    // One outline, just over the land's own: lifted any higher it parts from the coast when seen close up.
    const edge = new THREE.LineSegments(line, new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0 }));
    edge.scale.setScalar(1.0036);
    this.glow.opacity = 0;
    this.regionMats = [{ m: edge.material, base: 0.75 }];
    this.replace("regions", [cap, edge]);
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

  /** A shade for each point `fill` put in, for lines that fade along their length. */
  private tint(g: THREE.BufferGeometry, rgb: number[]): void {
    const had = g.getAttribute("color") as THREE.BufferAttribute | undefined;
    if (had && had.count * 3 === rgb.length) {
      (had.array as Float32Array).set(rgb);
      had.needsUpdate = true;
      return;
    }
    g.setAttribute("color", new THREE.Float32BufferAttribute(rgb, 3));
  }

  private add(layer: Layer, o: THREE.Object3D): void {
    o.traverse((x) => x.layers.set(NO_HOVER));
    this.groups[layer].add(o);
  }

  /** Swaps a layer's contents, freeing what it held. Materials kept on `this` are reused. */
  private replace(layer: Layer, parts: THREE.Object3D[]): void {
    const g = this.groups[layer];
    const kept = new Set<THREE.Material>([...Object.values(this.marks), this.day, this.glow]);
    for (const o of [...g.children] as (THREE.Mesh | THREE.LineSegments | THREE.Points)[]) {
      g.remove(o);
      o.geometry.dispose();
      const m = o.material as THREE.Material;
      if (!kept.has(m)) m.dispose();
    }
    for (const p of parts) this.add(layer, p);
  }
}
