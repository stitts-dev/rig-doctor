// The home view: what is at this PC, as a flat page. The Claude sessions running here, the ones
// waiting on you first, and the devices on its network, the ones to name first. world.ts decides when
// it shows and feeds it. Everything works with the mouse alone: the wallpaper is never sent the
// keyboard, so typing a name opens a small window of its own (naming.ts).

import { HomeCameras } from "./home-cameras";

export type Kind = "camera" | "light" | "other";
export interface Agent { name: string; project: string; state: "waiting" | "working" | "idle"; said: string }
export interface Device {
  id: number;
  name: string;
  self: boolean;
  router: boolean;
  named: boolean;
  /** What it was said to be when it was named here. */
  kind: Kind | null;
  /** What it looks like. A guess, and worded as one. */
  hint: Kind | null;
  speaks: string | null;
  /** The last part of its address, when it has no name. */
  ends: number | null;
}
export interface Show { agents: boolean; devices: boolean; said: boolean }

const STATE_ORDER = { waiting: 0, working: 1, idle: 2 };
const STATE_WORD = { waiting: "Waiting on you", working: "Working", idle: "Left open" };
const KIND_WORD: Record<Kind, string> = { camera: "Camera", light: "Light", other: "Device" };
/** Waiting first, then working, then idle, each in the order given. */
export const order = (agents: Agent[]): Agent[] => [...agents].sort((a, b) => STATE_ORDER[a.state] - STATE_ORDER[b.state]);

/** "Camera", or "Camera 2" when that is taken: the lowest number no other device has. */
export function freeName(kind: Kind, devices: Device[]): string {
  const taken = new Set(devices.map((d) => d.name.toLowerCase()));
  const word = KIND_WORD[kind];
  for (let n = 1; ; n++) {
    const name = n === 1 ? word : `${word} ${n}`;
    if (!taken.has(name.toLowerCase())) return name;
  }
}

/** A name that only says what the device is, as `freeName` gives. */
const PLAIN = new RegExp(`^(${Object.values(KIND_WORD).join("|")})( \\d+)?$`);
/** The most the backend takes (src-tauri/src/devices.rs). */
export const NAME_MAX = 40;

/** The name for a device said to be a `kind`: the one it has, unless that only said what it was. */
export const nameAs = (d: Device, kind: Kind, devices: Device[]): string =>
  d.named && !PLAIN.test(d.name) ? [...d.name].slice(0, NAME_MAX).join("") : freeName(kind, devices.filter((x) => x.id !== d.id));

type Attrs = { cls?: string; text?: string; key?: string; click?: () => void };
function el<K extends keyof HTMLElementTagNameMap>(tag: K, a: Attrs = {}, ...inside: (Node | null)[]): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (a.cls) e.className = a.cls;
  if (a.text != null) e.textContent = a.text;
  if (a.key) e.dataset.key = a.key;
  if (a.click) e.addEventListener("click", a.click);
  if (tag === "button") (e as HTMLButtonElement).type = "button";
  e.append(...inside.filter((n): n is Node => !!n));
  return e;
}

export interface HomeOptions {
  call: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
  /** Asks for the lists again, now. */
  refresh: () => Promise<void>;
  /** The build turned out to have cameras. */
  onExtras: () => void;
}

export class HomeView {
  private agents: Agent[] = [];
  private devices: Device[] = [];
  private show: Show = { agents: true, devices: true, said: true };
  private drawn = "";
  /** The device whose choices are open. */
  private naming: number | null = null;
  private looking = false;
  /** Asking whether this network is home, before the first look round it. */
  private asking = false;
  private note = "";
  private body = el("div", { cls: "hv-body" });
  private say = el("p", { cls: "hv-say" });
  private find = el("button", { cls: "hv-btn hv-main", key: "find", click: () => void this.look() });

  private confirm = el(
    "div",
    { cls: "hv-pick" },
    el("button", { cls: "hv-btn hv-main", text: "Yes, look now", key: "yes", click: () => void this.look(true) }),
    el("button", { cls: "hv-btn", text: "Cancel", key: "no", click: () => this.ask(false) }),
  );

  readonly cameras: HomeCameras;

  constructor(root: HTMLElement, private o: HomeOptions) {
    this.cameras = new HomeCameras(o.call, o.onExtras);
    this.say.setAttribute("role", "status");
    root.append(el("div", { cls: "hv" }, el("header", { cls: "hv-head" }, el("h1", { text: "Home" }), this.say, this.find, this.confirm), this.body));
  }

  /** Closes what is open in the page. False when nothing was. */
  cancel(): boolean {
    if (this.cameras.cancel()) return true;
    if (this.naming == null && !this.asking) return false;
    if (this.asking) this.ask(false);
    else this.choose(null);
    return true;
  }

  update(agents: Agent[], devices: Device[], show: Show): void {
    this.agents = order(agents);
    this.devices = devices;
    this.show = show;
    if (this.naming != null && !devices.some((d) => d.id === this.naming)) this.naming = null;
    this.draw();
  }

  /** Whether Home can be seen, and whether its Cameras switch is on. */
  setCameras(visible: boolean, on: boolean): void {
    this.cameras.set(visible, on);
    this.draw();
  }

  /** Writes the page again, but only when something on it changed. Focus and scroll stay put. */
  private draw(): void {
    const now = JSON.stringify([this.agents, this.devices, this.show, this.naming, this.looking, this.asking, this.note, this.cameras.shown]);
    if (now === this.drawn) return;
    this.drawn = now;
    const focused = (document.activeElement as HTMLElement | null)?.dataset?.key;
    const scrolled = this.body.scrollTop;
    this.say.textContent = this.note;
    this.find.hidden = !this.show.devices;
    // Not `disabled`, which would drop the focus.
    this.find.setAttribute("aria-disabled", String(this.looking));
    this.find.hidden ||= this.asking;
    this.confirm.hidden = !this.asking || !this.show.devices;
    this.find.textContent = this.looking ? "Looking…" : "Find devices";
    // The camera card stays where it is: taking it out would interrupt its video.
    const cameras = this.cameras.shown ? this.cameras.el : null;
    if (cameras && !cameras.isConnected) this.body.append(cameras);
    for (const n of [...this.body.children]) if (n !== cameras) n.remove();
    if (this.show.agents) this.body.insertBefore(this.agentList(), cameras);
    if (this.show.devices) this.body.append(this.deviceList());
    this.body.classList.toggle("cams", !!cameras);
    if (!this.show.agents && !this.show.devices && !cameras) this.body.append(el("p", { cls: "hv-none", text: "Both lists are turned off. Turn them on in the menu, bottom right." }));
    this.body.classList.toggle("one", !(this.show.agents && this.show.devices));
    this.body.scrollTop = scrolled;
    if (focused) this.body.querySelector<HTMLElement>(`[data-key="${focused}"]`)?.focus({ preventScroll: true });
  }

  private agentList(): HTMLElement {
    const waiting = this.agents.filter((a) => a.state === "waiting").length;
    const title = waiting ? `${waiting} agent${waiting === 1 ? " is" : "s are"} waiting on you` : "Agents on this PC";
    const rows = this.agents.map((a) => {
      const under = a.state === "waiting" && a.said ? a.said : a.project;
      return el("li", { cls: `hv-row ${a.state}` }, el("div", { cls: "hv-what" }, el("b", { text: a.name }), el("span", { text: under })), el("span", { cls: "hv-state", text: STATE_WORD[a.state] }));
    });
    return el(
      "section",
      { cls: `hv-card hv-agents${waiting ? " need" : ""}` },
      el("div", { cls: "hv-top" }, el("h2", { text: title }), waiting ? el("button", { cls: "hv-btn hv-main", text: "Open Claude", key: "claude", click: () => void this.openClaude() }) : null),
      rows.length ? el("ul", {}, ...rows) : el("p", { cls: "hv-none", text: "No Claude sessions are running." }),
    );
  }

  private deviceList(): HTMLElement {
    const mine = this.devices.filter((d) => d.self || d.router);
    const rest = this.devices.filter((d) => !d.self && !d.router);
    const groups: [string, Device[]][] = [
      ["Needs a name", rest.filter((d) => !d.named)],
      ["Cameras", rest.filter((d) => d.named && d.kind === "camera")],
      ["Lights", rest.filter((d) => d.named && d.kind === "light")],
      ["Other devices", rest.filter((d) => d.named && d.kind !== "camera" && d.kind !== "light")],
      ["This network", mine],
    ];
    const n = this.devices.length;
    const parts = groups.filter(([, list]) => list.length).map(([name, list]) => el("div", { cls: "hv-group" }, el("h3", { text: name }), el("ul", {}, ...list.map((d) => this.deviceRow(d)))));
    return el(
      "section",
      { cls: "hv-card hv-devices" },
      el("div", { cls: "hv-top" }, el("h2", { text: n ? `${n} device${n === 1 ? "" : "s"} on your network` : "Devices" })),
      parts.length ? el("div", { cls: "hv-groups" }, ...parts) : el("p", { cls: "hv-none", text: "No devices seen yet. Press Find devices to look." }),
    );
  }

  private about(d: Device): string {
    const speaks = d.speaks ? `Supports ${d.speaks}` : "";
    if (d.self) return "You are here";
    if (d.router) return "Your router";
    const what = d.named ? "" : d.hint ? `Looks like a ${d.hint}` : "";
    return [what, speaks, d.ends == null ? "" : `Address ends in .${d.ends}`].filter(Boolean).join(" · ") || "On your network";
  }

  private deviceRow(d: Device): HTMLElement {
    const what = el("div", { cls: "hv-what" }, el("b", { text: d.name }), el("span", { text: this.about(d) }));
    if (d.self || d.router) return el("li", { cls: "hv-row" }, what);
    if (this.naming !== d.id) {
      const b = el("button", { cls: `hv-btn${d.named ? " hv-quiet" : ""}`, text: d.named ? "Rename" : "Name it", key: `name-${d.id}`, click: () => this.choose(d.id) });
      b.setAttribute("aria-label", `${d.named ? "Rename" : "Name"} ${d.name}${d.ends == null ? "" : ` ending in ${d.ends}`}`);
      return el("li", { cls: "hv-row" }, what, b);
    }
    // The likely answer first.
    const kinds: Kind[] = (["camera", "light", "other"] as Kind[]).sort((a, b) => Number(b === d.hint) - Number(a === d.hint));
    const pick = el(
      "div",
      { cls: "hv-pick" },
      ...kinds.map((k, i) => el("button", { cls: `hv-btn${k === d.hint ? " hv-main" : ""}`, text: k === "other" ? "Other" : KIND_WORD[k], key: i ? `kind-${k}` : "kind", click: () => void this.name(d, k) })),
      el("button", { cls: "hv-btn", text: "Type a name…", key: "type", click: () => void this.type(d) }),
      el("button", { cls: "hv-btn hv-quiet", text: "Cancel", key: "cancel", click: () => this.choose(null) }),
    );
    pick.setAttribute("role", "group");
    pick.setAttribute("aria-label", `What is ${d.name}?`);
    return el("li", { cls: "hv-row open" }, what, pick);
  }

  private choose(id: number | null): void {
    const was = this.naming;
    this.naming = id;
    this.draw();
    this.body.querySelector<HTMLElement>(`[data-key="${id == null ? `name-${was}` : "kind"}"]`)?.focus({ preventScroll: true });
  }

  private tell(note: string): void {
    this.note = note;
    this.draw();
  }

  private async name(d: Device, kind: Kind): Promise<void> {
    const name = nameAs(d, kind, this.devices);
    try {
      await this.o.call("home_name", { id: d.id, name, kind });
      this.naming = null;
      this.note = `Saved as ${name}.`;
      await this.o.refresh();
      this.draw();
    } catch (e) {
      this.tell(`Not saved. ${String(e)}`);
    }
  }

  private async type(d: Device): Promise<void> {
    try {
      await this.o.call("home_name_box", { id: d.id });
      this.choose(null);
    } catch (e) {
      this.tell(`The naming box didn't open. ${String(e)}`);
    }
  }

  private async openClaude(): Promise<void> {
    try {
      await this.o.call("home_open_claude");
    } catch (e) {
      this.tell(`Claude didn't open. ${String(e)}`);
    }
  }

  private ask(on: boolean): void {
    this.asking = on;
    this.tell(on ? "Is this your home network? Rig Doctor will look at every device on it. It signs in to nothing." : "");
    (on ? this.confirm.querySelector("button")! : this.find).focus();
  }

  private async look(isHome = false): Promise<void> {
    if (this.looking) return;
    this.looking = true;
    this.asking = false;
    this.tell("Looking round your network. This takes up to a minute.");
    try {
      const f = await this.o.call<{ ask: boolean; new: number; cut_short: boolean }>("home_scan", { isHome });
      if (f.ask) {
        this.looking = false;
        return this.ask(true);
      }
      const found = f.new ? `Found ${f.new} new device${f.new === 1 ? "" : "s"}.` : "Nothing new found.";
      this.note = f.cut_short ? `Stopped because a game started. ${found}` : found;
      await this.o.refresh();
    } catch (e) {
      this.note = String(e);
    }
    this.looking = false;
    this.draw();
  }
}
