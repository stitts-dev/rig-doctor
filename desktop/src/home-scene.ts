// The wallpaper's home scene: what is at this PC. The devices on its network stand round the
// router, this PC tall at the front, and the Claude sessions running here circle above it, the
// ones waiting on you lit and pulsing. A card on each side lists them. wallpaper.ts decides when
// it shows and feeds it; nothing here asks for data or draws while it is not showing.
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";

export interface Agent { name: string; project: string; state: "waiting" | "working" | "idle"; said: string }
export interface Device { name: string; self: boolean; router: boolean; named: boolean }
export interface Show { agents: boolean; devices: boolean; said: boolean }

/** Most pieces drawn. The rest are counted in a "+N more" row. */
export const MAX_AGENTS = 12;
export const MAX_DEVICES = 24;
/** How long a hovered piece takes to grow and to settle back, as on the globe. */
const FADE_MS = 450;
/** The pointer picks the piece within this many px of it. */
const PICK_PX = 30;
const RING = 9;
const PC_H = 2.4;
const LIFT = 4.2;
const WHITE = 0xffffff;

const STATE_ORDER = { waiting: 0, working: 1, idle: 2 };
/** Waiting first, then working, then idle, each in the order given. */
export const order = (agents: Agent[]): Agent[] => [...agents].sort((a, b) => STATE_ORDER[a.state] - STATE_ORDER[b.state]);
/** The first `max`, and how many were left out. */
export const shown = <T>(all: T[], max: number): { list: T[]; more: number } => ({ list: all.slice(0, max), more: Math.max(0, all.length - max) });

const reduceMotion = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;
const line = (opacity: number): THREE.LineBasicMaterial => new THREE.LineBasicMaterial({ color: WHITE, transparent: true, opacity });
const path = (points: THREE.Vector3[], opacity: number): THREE.Line => new THREE.Line(new THREE.BufferGeometry().setFromPoints(points), line(opacity));
const div = (cls: string, text = ""): HTMLDivElement => {
  const d = document.createElement("div");
  d.className = cls;
  d.textContent = text;
  return d;
};

/** A piece with a name tag and a row in a card: the three light together. */
interface Thing { at: THREE.Object3D; tag: HTMLElement; row: HTMLElement; size: number }

export class HomeScene {
  private renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(38, 1, 0.1, 400);
  private ctl: OrbitControls;
  /** Everything `update` builds. The floor, camera and controls stay as they are. */
  private pieces = new THREE.Group();
  private carousel = new THREE.Group();
  private pulses: THREE.Mesh[] = [];
  private sparks: THREE.Mesh[] = [];
  private things: Thing[] = [];
  private hot: Thing | null = null;
  private mouse: { x: number; y: number } | null = null;
  private cards: { agents: HTMLDivElement; devices: HTMLDivElement };
  private tags: HTMLDivElement;
  private drawn = "";
  private raf = 0;
  private last = 0;

  constructor(el: HTMLElement, onBack: () => void) {
    this.renderer.setPixelRatio(devicePixelRatio);
    el.appendChild(this.renderer.domElement);
    this.camera.position.set(0, 16, 35);
    this.ctl = new OrbitControls(this.camera, this.renderer.domElement);
    this.ctl.target.set(0, 3.2, 0);
    this.ctl.enableDamping = true;
    this.ctl.dampingFactor = 0.035;
    this.ctl.enablePan = false;
    this.ctl.minDistance = 16;
    this.ctl.maxDistance = 60;
    this.ctl.maxPolarAngle = Math.PI * 0.49;
    this.ctl.autoRotateSpeed = 0.35;

    // The floor: three faint rings, so the pieces stand on something.
    for (const r of [RING / 2, RING, RING * 1.5]) {
      const ring = Array.from({ length: 97 }, (_, i) => new THREE.Vector3(Math.cos((i / 96) * Math.PI * 2) * r, 0, Math.sin((i / 96) * Math.PI * 2) * r));
      this.scene.add(path(ring, r === RING ? 0.16 : 0.07));
    }
    this.scene.add(this.pieces);

    this.cards = { agents: div("hs-card hs-agents"), devices: div("hs-card hs-devices") };
    this.tags = div("hs-tags");
    const back = document.createElement("button");
    back.type = "button";
    back.className = "hs-back";
    back.textContent = "Back to the world";
    back.addEventListener("click", onBack);
    el.append(this.cards.agents, this.cards.devices, this.tags, back);

    this.renderer.domElement.addEventListener("mousemove", (e) => (this.mouse = { x: e.clientX, y: e.clientY }));
    this.renderer.domElement.addEventListener("mouseleave", () => ((this.mouse = null), this.heat(null)));
    addEventListener("resize", this.size);
    this.size();
  }

  /** Pixels drawn per CSS pixel, and how fast a dragged view settles (per frame). See perf.ts. */
  setDrawing(ratio: number, damping: number): void {
    this.renderer.setPixelRatio(ratio);
    this.ctl.dampingFactor = damping;
  }

  /** Starts or stops drawing. Stopped, it costs nothing. */
  setActive(on: boolean): void {
    cancelAnimationFrame(this.raf);
    if (on) {
      this.size();
      this.last = 0;
      this.raf = requestAnimationFrame(this.tick);
    }
  }

  /** New lists, or a switch turned. The pieces are rebuilt; the camera stays where it was turned to. */
  update(agents: Agent[], devices: Device[], show: Show): void {
    const sig = JSON.stringify([agents, devices, show]);
    if (sig === this.drawn) return;
    this.drawn = sig;
    this.clear();

    // This PC stands at the front, whether or not the rest of the network is shown.
    const pc = new THREE.Vector3(0, 0, RING);
    const self = devices.find((d) => d.self);
    const pcPiece = this.column(1, PC_H, 1);
    pcPiece.position.copy(pc);
    this.pieces.add(pcPiece);

    this.cards.devices.hidden = !show.devices;
    if (show.devices) {
      // Named devices before unnamed ones, so a full ring keeps the ones that can be told apart.
      const rest = devices.filter((d) => !d.self && !d.router).sort((a, b) => Number(b.named) - Number(a.named));
      const router = devices.find((d) => d.router);
      const { list, more } = shown(rest, MAX_DEVICES - 1 - Number(!!router));
      this.head(this.cards.devices, "Home network", `${devices.length} device${devices.length === 1 ? "" : "s"}`);
      if (router) {
        const hub = this.column(1.1, 1.3, 0.8);
        this.pieces.add(hub);
        this.pieces.add(path([new THREE.Vector3(0, 0.02, 0), pc.clone().setY(0.02)], 0.5));
        this.thing(hub, this.cards.devices, "Router", "gateway", "", false);
      }
      if (self) this.thing(pcPiece, this.cards.devices, self.name, "this PC", "", false);
      list.forEach((d, i) => {
        // Round the ring from beside this PC, which holds the front place.
        const a = Math.PI / 2 + ((i + 1) / (list.length + 1)) * Math.PI * 2;
        const p = new THREE.Vector3(Math.cos(a) * RING, 0, Math.sin(a) * RING);
        const c = this.column(0.55, 0.8, d.named ? 0.6 : 0.3);
        c.position.copy(p);
        this.pieces.add(c);
        if (router) this.pieces.add(path([new THREE.Vector3(0, 0.02, 0), p.clone().setY(0.02)], 0.18));
        this.thing(c, this.cards.devices, d.name, d.named ? "online" : "unnamed", "", false);
      });
      if (more) this.cards.devices.append(div("hs-more", `+${more} more`));
    }

    this.cards.agents.hidden = !show.agents;
    if (show.agents) {
      const all = order(agents);
      const waiting = all.filter((a) => a.state === "waiting").length;
      const others = all.length - waiting;
      this.head(this.cards.agents, "Agents on this PC", all.length ? `${waiting} waiting on you · ${others} other${others === 1 ? "" : "s"}` : "None running");
      const { list, more } = shown(all, MAX_AGENTS);
      // A slow carousel above this PC.
      this.carousel = new THREE.Group();
      this.carousel.position.set(pc.x, PC_H + LIFT, pc.z);
      this.pieces.add(this.carousel);
      if (list.length) this.pieces.add(path([pc.clone().setY(PC_H), pc.clone().setY(PC_H + LIFT)], 0.35));
      list.forEach((a, i) => {
        const ang = (i / list.length) * Math.PI * 2;
        const need = a.state === "waiting";
        const g = new THREE.Group();
        g.position.set(Math.cos(ang) * 4.4, need ? 0.5 : 0, Math.sin(ang) * 4.4);
        const body = new THREE.OctahedronGeometry(need ? 0.5 : 0.36);
        if (need) {
          // Waiting on you: solid, with a thin ring pulsing out of it.
          g.add(new THREE.Mesh(body, new THREE.MeshBasicMaterial({ color: WHITE })));
          const ring = new THREE.Mesh(new THREE.RingGeometry(0.965, 1, 64), new THREE.MeshBasicMaterial({ color: WHITE, transparent: true, side: THREE.DoubleSide, depthWrite: false }));
          g.add(ring);
          this.pulses.push(ring);
        } else {
          g.add(new THREE.Mesh(body, new THREE.MeshBasicMaterial({ color: 0x0c0c0c })));
          g.add(new THREE.LineSegments(new THREE.EdgesGeometry(body), line(a.state === "working" ? 0.9 : 0.3)));
        }
        if (a.state === "working") {
          // Working: a spark runs up its line, out past the top of the scene.
          g.add(path([new THREE.Vector3(), new THREE.Vector3(0, 26, 0)], 0.14));
          const spark = new THREE.Mesh(new THREE.SphereGeometry(0.09), new THREE.MeshBasicMaterial({ color: WHITE }));
          g.add(spark);
          this.sparks.push(spark);
        }
        this.carousel.add(g);
        this.carousel.add(path([new THREE.Vector3(), g.position.clone()], need ? 0.4 : 0.12));
        this.thing(g, this.cards.agents, a.name, a.state, need && show.said && a.said ? a.said : a.project, need).tag.classList.add("agent");
      });
      if (more) this.cards.agents.append(div("hs-more", `+${more} more`));
    }
  }

  /** A six-sided column, shaded faces under white edges: the same piece as the wallpaper's towers. */
  private column(r: number, h: number, edge: number): THREE.Group {
    const g = new THREE.Group();
    const geo = new THREE.CylinderGeometry(r, r, h, 6);
    geo.translate(0, h / 2, 0);
    g.add(new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color: 0x101010 })));
    g.add(new THREE.LineSegments(new THREE.EdgesGeometry(geo), line(edge)));
    return g;
  }

  private head(card: HTMLElement, kicker: string, title: string): void {
    card.append(div("k", kicker), div("t", title));
  }

  /** Gives a piece its name tag and its row. Names go in as text, never as markup. */
  private thing(at: THREE.Object3D, card: HTMLElement, name: string, state: string, sub: string, need: boolean): Thing {
    const tag = div("hs-tag", name);
    this.tags.append(tag);
    const row = div(`hs-row${need ? " need" : ""}`);
    const top = div("n");
    const label = document.createElement("span");
    label.textContent = name;
    const status = document.createElement("span");
    status.className = "s";
    status.textContent = state;
    top.append(label, status);
    row.append(top);
    if (sub) row.append(div("q", sub));
    card.append(row);
    const t: Thing = { at, tag, row, size: 1 };
    row.addEventListener("mouseenter", () => this.heat(t));
    row.addEventListener("mouseleave", () => this.heat(null));
    this.things.push(t);
    return t;
  }

  private clear(): void {
    this.pieces.traverse((o) => {
      const m = o as THREE.Mesh;
      m.geometry?.dispose();
      (m.material as THREE.Material | undefined)?.dispose();
    });
    this.pieces.clear();
    this.pulses = [];
    this.sparks = [];
    this.things = [];
    this.hot = null;
    this.tags.replaceChildren();
    this.cards.agents.replaceChildren();
    this.cards.devices.replaceChildren();
  }

  private heat(t: Thing | null): void {
    if (t === this.hot) return;
    for (const x of [this.hot, t]) {
      x?.row.classList.toggle("hot", x === t);
      x?.tag.classList.toggle("hot", x === t);
    }
    this.hot = t;
  }

  private size = (): void => {
    this.renderer.setSize(innerWidth, innerHeight);
    this.camera.aspect = innerWidth / innerHeight;
    this.camera.updateProjectionMatrix();
  };

  private tick = (now: number): void => {
    this.raf = requestAnimationFrame(this.tick);
    const still = reduceMotion();
    const dt = this.last ? Math.min(100, now - this.last) : 16;
    this.last = now;
    this.ctl.autoRotate = !still;
    if (!still) this.carousel.rotation.y = now / 9000;
    const q = new THREE.Quaternion();
    for (const p of this.pulses) {
      const k = still ? 0.5 : (now / 1600) % 1;
      p.scale.setScalar(0.55 + k * 0.75);
      (p.material as THREE.MeshBasicMaterial).opacity = 0.55 * (1 - k);
      // Flat to the camera, whichever way the carousel has turned.
      p.quaternion.copy(this.camera.quaternion).premultiply(p.parent!.getWorldQuaternion(q).invert());
    }
    for (const s of this.sparks) s.position.y = still ? 2 : ((now / 900) % 1) * 26;
    this.ctl.update(dt / 1000);

    // Tags follow their pieces; the piece nearest the pointer lights with its row.
    const v = new THREE.Vector3();
    let near: Thing | null = null;
    let best = PICK_PX;
    for (const t of this.things) {
      t.at.getWorldPosition(v).project(this.camera);
      const x = ((v.x + 1) / 2) * innerWidth;
      const y = ((1 - v.y) / 2) * innerHeight;
      t.tag.style.transform = `translate(${Math.round(x + 14)}px, ${Math.round(y - 22)}px)`;
      const d = this.mouse ? Math.hypot(x - this.mouse.x, y - this.mouse.y) : Infinity;
      if (d < best) (best = d), (near = t);
      // A lit piece grows slowly and settles back as slowly.
      const want = t === this.hot ? 1.35 : 1;
      const step = still ? 1 : (dt / FADE_MS) * 0.35;
      t.size = want > t.size ? Math.min(want, t.size + step) : Math.max(want, t.size - step);
      t.at.scale.setScalar(t.size);
    }
    if (this.mouse) this.heat(near);
    this.renderer.render(this.scene, this.camera);
  };
}
