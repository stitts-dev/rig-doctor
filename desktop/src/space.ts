// What is beyond the satellites, seen by zooming out. Everything drawn is measured or published:
//   orbits    the GPS satellites' real orbits and where each one is, and the ring of geostationary
//             orbit. They are 20,000 to 36,000 km up, so they fade in only once the camera is out past them.
//   moon      the Moon where it really is (to about a degree), lit by the Sun as it is right now,
//             and the path it takes over the next month
//   launches  the next rocket launches from the public schedule, at their pads, with a countdown
//
// Each layer is a draw call or two, none answers globe.gl's own hover test (NO_HOVER), and the
// whole lot is worked out once a second at most.

import * as THREE from "three";
import { gstime, propagate, twoline2satrec, type SatRec } from "satellite.js";
import { NO_HOVER, type RouteGlobe } from "./globe";
import type { Tle } from "./globe-extras";

export const SPACE_LAYERS = ["orbits", "moon", "launches"] as const;
export type SpaceLayer = (typeof SPACE_LAYERS)[number];

/** A launch from the schedule (the backend's `Launch`). Text is plain: it is escaped before it is shown. */
export interface Launch {
  rocket: string;
  provider: string;
  mission: string;
  about: string;
  orbit: string;
  status: string;
  net: string;
  pad: string;
  place: string;
  lat: number;
  lng: number;
}

const EARTH_KM = 6371;
const MOON_KM = 1737;
const GEO_KM = 42_164;
/** How often positions are worked out again. Out here a second moves nothing a pixel. */
const LOOK_MS = 1000;
/** The Moon's path ahead is drawn again this often. */
const MOON_PATH_MS = 6 * 3600_000;
/** A launch this long past its time, and not in flight, is dropped. */
const LAUNCH_KEEP_MS = 6 * 3600_000;
const PICK_PX = 14;
const HOVER_MS = 90;

const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const rad = Math.PI / 180;
const smooth = (a: number, b: number, x: number): number => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};

/**
 * Where the Moon is: the point straight under it and how far away it is (Earth radii), to about a
 * degree and a few hundred km. The Astronomical Almanac's low-precision series.
 */
export function moonAt(at: Date, gmst = gstime(at)): { lat: number; lng: number; dist: number; elong: number } {
  const T = (at.getTime() / 86_400_000 + 2440587.5 - 2451545) / 36525;
  const s = (a: number, b: number): number => Math.sin((a + b * T) * rad);
  const c = (a: number, b: number): number => Math.cos((a + b * T) * rad);
  const lam = 218.32 + 481267.881 * T + 6.29 * s(135, 477198.87) - 1.27 * s(259.3, -413335.36) + 0.66 * s(235.7, 890534.22) + 0.21 * s(269.9, 954397.74) - 0.19 * s(357.5, 35999.05) - 0.11 * s(186.5, 966404.03);
  const bet = 5.13 * s(93.3, 483202.02) + 0.28 * s(228.2, 960400.89) - 0.28 * s(318.3, 6003.15) - 0.17 * s(217.6, -407332.21);
  const par = 0.9508 + 0.0518 * c(135, 477198.87) + 0.0095 * c(259.3, -413335.36) + 0.0078 * c(235.7, 890534.22) + 0.0028 * c(269.9, 954397.74);
  // The Sun's longitude on the ecliptic, for which side is lit and whether it is waxing.
  const d = T * 36525;
  const g = (357.528 + 0.9856003 * d) * rad;
  const sun = 280.46 + 0.9856474 * d + 1.915 * Math.sin(g) + 0.02 * Math.sin(2 * g);
  const eps = 23.439 * rad;
  const [l, b] = [lam * rad, bet * rad];
  const ra = Math.atan2(Math.sin(l) * Math.cos(eps) - Math.tan(b) * Math.sin(eps), Math.cos(l));
  const dec = Math.asin(Math.sin(b) * Math.cos(eps) + Math.cos(b) * Math.sin(eps) * Math.sin(l));
  const lng = ((((ra - gmst) / rad + 540) % 360) + 360) % 360 - 180;
  return { lat: dec / rad, lng, dist: 1 / Math.sin(par * rad), elong: ((((lam - sun) % 360) + 360) % 360) };
}

/** A launch pad's mark: a small upward chevron, `px` across, that keeps its size on screen. */
function chevron(px: number, opacity: number): THREE.PointsMaterial {
  const S = 64;
  const cv = document.createElement("canvas");
  cv.width = cv.height = S;
  const x = cv.getContext("2d")!;
  x.strokeStyle = "#fff";
  x.lineWidth = (1.4 / px) * S;
  x.lineJoin = "round";
  x.beginPath();
  x.moveTo(S * 0.2, S * 0.78);
  x.lineTo(S * 0.5, S * 0.2);
  x.lineTo(S * 0.8, S * 0.78);
  x.moveTo(S * 0.5, S * 0.2);
  x.lineTo(S * 0.5, S * 0.62);
  x.stroke();
  return new THREE.PointsMaterial({ color: 0xffffff, map: new THREE.CanvasTexture(cv), size: px, sizeAttenuation: false, transparent: true, opacity, depthWrite: false });
}

/** "in 2 d 4 h", "in 12 min", "3 h ago": how far off a moment is, to the two largest units. */
function until(ms: number): string {
  const a = Math.abs(ms);
  const d = Math.floor(a / 86_400_000);
  const h = Math.floor((a % 86_400_000) / 3_600_000);
  const m = Math.floor((a % 3_600_000) / 60_000);
  const sec = Math.floor((a % 60_000) / 1000);
  const t = d ? `${d} d ${h} h` : h ? `${h} h ${m} min` : m ? `${m} min ${sec} s` : `${sec} s`;
  return ms >= 0 ? `in ${t}` : `${t} ago`;
}

interface Pad {
  lat: number;
  lng: number;
  /** This pad's launches, soonest first. */
  launches: Launch[];
}

type Picked = { kind: "moon" } | { kind: "pad"; pad: Pad };

export class Space {
  private scene: THREE.Scene;
  private R: number;
  private on: Record<SpaceLayer, boolean> = { orbits: true, moon: true, launches: true };
  private groups = {} as Record<SpaceLayer, THREE.Group>;
  private active = false;
  private raf = 0;
  private lastLook = 0;
  private lastPath = 0;
  private lastHover = 0;
  // Orbits.
  private gps: SatRec[] = [];
  /** The sidereal angle the GPS orbits and the Moon's path were drawn at. The Earth turns under them since: they are turned back to match. */
  private gpsSky = 0;
  private pathSky = 0;
  private gpsLines = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0, depthWrite: false }));
  private gpsDots = new THREE.Points(new THREE.BufferGeometry(), new THREE.PointsMaterial({ color: 0xffffff, size: 3, sizeAttenuation: false, transparent: true, opacity: 0, depthWrite: false }));
  private geo: THREE.Line;
  // The Moon.
  private moon: THREE.Mesh;
  private moonPath = new THREE.Line(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0, depthWrite: false }));
  private moonNow = moonAt(new Date());
  private lit = new THREE.ShaderMaterial({
    uniforms: { sun: { value: new THREE.Vector3(1, 0, 0) } },
    vertexShader: `varying vec3 vN; void main() { vN = normalize(mat3(modelMatrix) * normal); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
    // Grey on the lit side, near black on the dark side, with a soft line between: a pencil Moon.
    fragmentShader: `uniform vec3 sun; varying vec3 vN; void main() { float k = smoothstep(-0.08, 0.25, dot(normalize(vN), sun)); gl_FragColor = vec4(vec3(0.05 + 0.75 * k), 1.0); }`,
  });
  // Launches.
  private pads: Pad[] = [];
  private padMarks = new THREE.Points(new THREE.BufferGeometry(), chevron(11, 0.75));
  private nextMark = new THREE.Points(new THREE.BufferGeometry(), chevron(15, 1));
  private next: Pad | null = null;
  // The card.
  private card: HTMLDivElement;
  private mouse: { x: number; y: number } | null = null;
  private picked: Picked | null = null;

  constructor(private globe: RouteGlobe, private el: HTMLElement) {
    this.scene = globe.gl.scene();
    this.R = globe.gl.getGlobeRadius();
    for (const l of SPACE_LAYERS) {
      const g = new THREE.Group();
      g.name = `space-${l}`;
      this.groups[l] = g;
      this.scene.add(g);
    }
    // The geostationary ring: where satellites keep pace with the Earth's turn, over the equator.
    const ring: number[] = [];
    for (let i = 0; i <= 180; i++) ring.push(...globe.world(0, i * 2 - 180, GEO_KM / EARTH_KM - 1).toArray());
    this.geo = new THREE.Line(this.buffer(ring), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0, depthWrite: false }));
    this.add("orbits", this.gpsLines, this.gpsDots, this.geo);
    this.moon = new THREE.Mesh(new THREE.SphereGeometry((MOON_KM / EARTH_KM) * this.R, 48, 24), this.lit);
    this.add("moon", this.moon, this.moonPath);
    this.add("launches", this.padMarks, this.nextMark);

    this.card = document.createElement("div");
    this.card.className = "wp-sat";
    el.appendChild(this.card);
    el.addEventListener("mousemove", (e) => (this.mouse = { x: e.clientX, y: e.clientY }));
    el.addEventListener("mouseleave", () => (this.mouse = null));
  }

  setActive(on: boolean): void {
    if (on === this.active) return;
    this.active = on;
    cancelAnimationFrame(this.raf);
    if (on) this.raf = requestAnimationFrame(this.tick);
  }

  setLayer(layer: SpaceLayer, on: boolean): void {
    this.on[layer] = on;
    this.groups[layer].visible = on;
  }

  /** Orbits from the catalogue: the GPS ones among them are drawn. */
  setOrbits(tles: Tle[]): void {
    this.gps = [];
    for (const t of tles) {
      if (!/^GPS\b/.test(t.name.trim())) continue;
      try {
        this.gps.push(twoline2satrec(t.l1, t.l2));
      } catch {
        // Left out.
      }
    }
    // Each one's lap (about 12 hours), drawn once against the stars as they stand now, so each
    // orbit is the clean loop it really is, not its track over the turning Earth.
    const xyz: number[] = [];
    const now = Date.now();
    const sky = gstime(new Date(now));
    for (const rec of this.gps) {
      const lapMs = ((2 * Math.PI) / rec.no) * 60_000;
      let last: THREE.Vector3 | null = null;
      for (let i = 0; i <= 96; i++) {
        const v = this.satAt(rec, new Date(now + (i / 96) * lapMs), sky);
        if (v && last) xyz.push(last.x, last.y, last.z, v.x, v.y, v.z);
        last = v;
      }
    }
    this.fill(this.gpsLines.geometry, xyz);
    this.gpsSky = sky;
    this.lastLook = 0;
  }

  setLaunches(list: Launch[]): void {
    const pads: Pad[] = [];
    for (const l of [...list].sort((a, b) => Date.parse(a.net) - Date.parse(b.net))) {
      const pad = pads.find((p) => Math.abs(p.lat - l.lat) < 0.05 && Math.abs(p.lng - l.lng) < 0.05);
      if (pad) pad.launches.push(l);
      else pads.push({ lat: l.lat, lng: l.lng, launches: [l] });
    }
    this.pads = pads;
    this.placePads();
  }

  /** Each pad with a launch still to come (or in the air); the soonest of all gets the larger mark. */
  private placePads(): void {
    const now = Date.now();
    const live = (l: Launch): boolean => l.status === "In Flight" || Date.parse(l.net) > now - LAUNCH_KEEP_MS;
    for (const p of this.pads) p.launches = p.launches.filter(live);
    this.pads = this.pads.filter((p) => p.launches.length);
    const soon = (p: Pad): number => Date.parse(p.launches[0].net);
    this.next = this.pads.reduce<Pad | null>((a, p) => (!a || (soon(p) > now - 3600_000 && soon(p) < soon(a)) ? p : a), null);
    const at = (p: Pad): number[] => this.globe.world(p.lat, p.lng, 0.005).toArray();
    this.fill(this.padMarks.geometry, this.pads.filter((p) => p !== this.next).flatMap(at));
    this.fill(this.nextMark.geometry, this.next ? at(this.next) : []);
  }

  private tick = (now: number): void => {
    if (!this.active) return;
    const cam = this.globe.gl.camera();
    const out = cam.position.length() / this.R;
    // The orbits sit far out: shown only once the camera is out past them, or they would cross the view.
    const k = smooth(3.2, 6, out);
    (this.gpsLines.material as THREE.LineBasicMaterial).opacity = 0.14 * k;
    (this.geo.material as THREE.LineBasicMaterial).opacity = 0.22 * k;
    (this.gpsDots.material as THREE.PointsMaterial).opacity = 0.8 * k;
    (this.moonPath.material as THREE.LineBasicMaterial).opacity = 0.16 * smooth(12, 30, out);
    // The soonest launch breathes.
    (this.nextMark.material as THREE.PointsMaterial).opacity = matchMedia("(prefers-reduced-motion: reduce)").matches ? 1 : 0.65 + 0.35 * Math.cos((now / 1600) * Math.PI * 2);
    if (now - this.lastLook > LOOK_MS || !this.lastLook) {
      this.lastLook = now;
      this.look();
    }
    if (now - this.lastHover > HOVER_MS) {
      this.lastHover = now;
      this.hover();
    }
    this.placeCard();
    this.raf = requestAnimationFrame(this.tick);
  };

  /** Where everything is this second. */
  private look(): void {
    const at = new Date();
    // Orbits are fixed against the stars and the globe turns with the Earth: turn them the other way.
    const sky = gstime(at);
    this.gpsLines.rotation.y = this.gpsSky - sky;
    this.moonPath.rotation.y = this.pathSky - sky;
    if (this.on.orbits && this.gps.length && this.groups.orbits.visible) {
      const xyz: number[] = [];
      for (const rec of this.gps) {
        const v = this.satAt(rec, at);
        if (v) xyz.push(v.x, v.y, v.z);
      }
      this.fill(this.gpsDots.geometry, xyz);
    }
    if (this.on.moon) {
      this.moonNow = moonAt(at);
      this.moon.position.copy(this.globe.world(this.moonNow.lat, this.moonNow.lng, this.moonNow.dist - 1));
      // The Sun is about 400 times further than the Moon: its direction from the Earth does for the Moon too.
      (this.lit.uniforms.sun.value as THREE.Vector3).copy(this.sunDir(at));
      if (at.getTime() - this.lastPath > MOON_PATH_MS || !this.lastPath) {
        this.lastPath = at.getTime();
        // Against the stars, not the turning Earth: every point as the sky stands now, so it draws as one loop.
        const path: number[] = [];
        for (let h = 0; h <= 28 * 24; h += 4) {
          const m = moonAt(new Date(at.getTime() + h * 3600_000), sky);
          path.push(...this.globe.world(m.lat, m.lng, m.dist - 1).toArray());
        }
        this.fill(this.moonPath.geometry, path);
        this.pathSky = sky;
        this.moonPath.rotation.y = 0;
      }
    }
    if (this.on.launches) {
      this.placePads();
      if (this.picked?.kind === "pad") this.card.innerHTML = this.describePad(this.picked.pad);
    }
    if (this.picked?.kind === "moon") this.card.innerHTML = this.describeMoon();
  }

  /** The direction of the Sun from the Earth's centre, in the globe's frame. */
  private sunDir(at: Date): THREE.Vector3 {
    const d = at.getTime() / 86_400_000 + 2440587.5 - 2451545;
    const g = (357.528 + 0.9856003 * d) * rad;
    const l = (280.46 + 0.9856474 * d + 1.915 * Math.sin(g) + 0.02 * Math.sin(2 * g)) * rad;
    const eps = 23.439 * rad;
    const ra = Math.atan2(Math.cos(eps) * Math.sin(l), Math.cos(l));
    const dec = Math.asin(Math.sin(eps) * Math.sin(l));
    const lng = ((((ra - gstime(at)) / rad + 540) % 360) + 360) % 360 - 180;
    return this.globe.world(dec / rad, lng, 0).normalize();
  }

  /** What is under the pointer: the Moon, or a launch pad on the near side. */
  private hover(): void {
    let pick: Picked | null = null;
    if (this.mouse) {
      const cam = this.globe.gl.camera();
      const box = this.el.getBoundingClientRect();
      const px = (v: THREE.Vector3): number => {
        const p = v.clone().project(cam);
        return p.z > 1 ? Infinity : Math.hypot(box.left + ((p.x + 1) / 2) * box.width - this.mouse!.x, box.top + ((1 - p.y) / 2) * box.height - this.mouse!.y);
      };
      let best = PICK_PX;
      if (this.on.launches)
        for (const pad of this.pads) {
          const v = this.globe.world(pad.lat, pad.lng, 0.005);
          if (v.dot(cam.position) <= this.R * this.R) continue;
          const d = px(v);
          if (d < best) (best = d), (pick = { kind: "pad", pad });
        }
      if (this.on.moon && !pick) {
        // Its disc on screen, or a little more when it is a speck.
        const edge = this.moon.position.clone().add(new THREE.Vector3().setFromMatrixColumn(cam.matrixWorld, 0).multiplyScalar((MOON_KM / EARTH_KM) * this.R));
        const reach = Math.max(PICK_PX, px(edge) === Infinity ? 0 : Math.abs(px(edge) - px(this.moon.position)) + 6);
        if (px(this.moon.position) < reach) pick = { kind: "moon" };
      }
    }
    const same = pick?.kind === this.picked?.kind && (pick?.kind !== "pad" || this.picked?.kind !== "pad" || pick.pad === this.picked.pad);
    if (!pick) {
      this.card.classList.remove("on");
      this.picked = null;
      return;
    }
    if (!same || !this.card.classList.contains("on")) {
      this.picked = pick;
      this.card.innerHTML = pick.kind === "moon" ? this.describeMoon() : this.describePad(pick.pad);
      this.card.classList.add("on");
    }
  }

  private describeMoon(): string {
    const m = this.moonNow;
    const lit = Math.round(((1 - Math.cos(m.elong * rad)) / 2) * 100);
    const phase = lit > 97 ? "Full" : lit < 3 ? "New" : m.elong < 180 ? "Waxing" : "Waning";
    return (
      `<div class="k">Moon</div><div class="t">The Moon</div>` +
      `<div class="d">Earth's only natural satellite. The same side always faces us, and its pull raises the tides.</div>` +
      this.row("Distance", `${Math.round(m.dist * EARTH_KM).toLocaleString()} km`) +
      this.row("Lit", `${lit}% · ${phase}`) +
      this.row("Overhead", `${Math.abs(m.lat).toFixed(1)}°${m.lat < 0 ? "S" : "N"} ${Math.abs(m.lng).toFixed(1)}°${m.lng < 0 ? "W" : "E"}`)
    );
  }

  private describePad(p: Pad): string {
    const l = p.launches[0];
    const ms = Date.parse(l.net) - Date.now();
    const status: Record<string, string> = { Go: "go for launch", TBD: "date not firm", TBC: "date to be confirmed", Hold: "on hold" };
    const when = l.status === "In Flight" ? "In flight now" : `${ms >= 0 ? "Lifts off" : "Lifted off"} ${until(ms)}${status[l.status] ? ` · ${status[l.status]}` : ""}`;
    const more = p.launches.length - 1;
    return (
      `<div class="k">Rocket launch</div><div class="t">${esc(l.rocket || l.mission)}</div>` +
      (l.about ? `<div class="d">${esc(l.about)}</div>` : "") +
      this.row("When", when) +
      (l.mission ? this.row("Mission", l.mission) : "") +
      (l.provider ? this.row("Flown by", l.provider) : "") +
      (l.orbit ? this.row("Going to", l.orbit) : "") +
      this.row("Pad", [l.pad, l.place].filter(Boolean).join(" · ")) +
      (more ? this.row("Also here", `${more} more launch${more === 1 ? "" : "es"} soon`) : "")
    );
  }

  private row(k: string, v: string): string {
    return `<div class="r"><span class="m">${k}</span><span>${esc(v)}</span></div>`;
  }

  /** Keeps the card beside what it describes: to the right, or to the left near the screen's edge. */
  private placeCard(): void {
    if (!this.picked) return;
    const v = this.picked.kind === "moon" ? this.moon.position : this.globe.world(this.picked.pad.lat, this.picked.pad.lng, 0.005);
    const box = this.el.getBoundingClientRect();
    const p = v.clone().project(this.globe.gl.camera());
    const x = box.left + ((p.x + 1) / 2) * box.width;
    const y = box.top + ((1 - p.y) / 2) * box.height;
    const left = x > box.right - 400;
    // Centred on it, but kept whole on screen: the Moon can sit right at an edge.
    const h = this.card.offsetHeight;
    const top = Math.min(Math.max(y - h / 2, box.top + 12), box.bottom - h - 12);
    this.card.style.transform = `translate(${Math.round(x + (left ? -18 : 18))}px, ${Math.round(top)}px) translate(${left ? "-100%" : "0"}, 0)`;
  }

  /** Where a satellite is at `at`, with the Earth turned as it is at sidereal angle `sky` (by default, as at `at`). */
  private satAt(rec: SatRec, at: Date, sky = gstime(at)): THREE.Vector3 | null {
    const p = propagate(rec, at)?.position;
    if (!p || typeof p !== "object") return null;
    const r = Math.hypot(p.x, p.y, p.z);
    const lat = Math.asin(p.z / r) / rad;
    const lng = ((((Math.atan2(p.y, p.x) - sky) / rad + 540) % 360) + 360) % 360 - 180;
    const v = this.globe.world(lat, lng, r / EARTH_KM - 1);
    return Number.isFinite(v.x) ? v : null;
  }

  private add(layer: SpaceLayer, ...parts: THREE.Object3D[]): void {
    for (const o of parts) {
      o.layers.set(NO_HOVER);
      o.frustumCulled = false;
      this.groups[layer].add(o);
    }
  }

  private buffer(xyz: number[]): THREE.BufferGeometry {
    return new THREE.BufferGeometry().setAttribute("position", new THREE.Float32BufferAttribute(xyz, 3));
  }

  private fill(g: THREE.BufferGeometry, xyz: number[]): void {
    // Moved every second: the same number of points goes into the buffer already there.
    const had = g.getAttribute("position") as THREE.BufferAttribute | undefined;
    if (had && had.count * 3 === xyz.length) {
      (had.array as Float32Array).set(xyz);
      had.needsUpdate = true;
      return;
    }
    g.setAttribute("position", new THREE.Float32BufferAttribute(xyz, 3));
  }
}
