// The Cameras card in the home view, only in a build that says it has them (`home_extras`). home-view.ts
// places it and says whether Home can be seen. The Blink side is src-tauri/src/blink.rs.
//
// Every picture starts hidden, and all are hidden again, their blob addresses revoked and the live
// view stopped, when Home closes or can't be seen, when the switch is off, on signing out, and 5
// minutes after the last press here. Nothing about cameras leaves this card.
//
// The card is written once and then changed in place, so a redraw never moves the focus, reloads a
// picture or interrupts the video.

import type { LiveVideo } from "./live-video";

export interface CameraSystem { id: number; name: string; armed: boolean }
export interface Camera {
  id: number;
  system: number;
  name: string;
  mini: boolean;
  online: boolean;
  battery_low: boolean | null;
  motion_on: boolean | null;
  /** Unix seconds. */
  picture_at: number | null;
  motion_at: number | null;
}
export interface Cameras { state: "out" | "ready" | "trouble"; trouble: string | null; systems: CameraSystem[]; cameras: Camera[]; watching: number | null }

type Call = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** The list is asked for at most this often, besides when the app says it changed. */
const LIST_MS = 60_000;
/** Pictures are put away this long after the last press here. */
const IDLE_MS = 5 * 60_000;
/** The app ends a live view after this long (blink.rs, LIVE_LONGEST). */
const LIVE_MS = 5 * 60_000;

const why = (e: unknown): string => (e instanceof Error ? e.message : String(e));

function ago(unix: number): string {
  const min = Math.floor((Date.now() / 1000 - unix) / 60);
  if (min < 1) return "just now";
  if (min < 60) return `${min} min ago`;
  if (min < 24 * 60) return `${Math.floor(min / 60)} h ago`;
  const days = Math.floor(min / (24 * 60));
  return `${days} day${days === 1 ? "" : "s"} ago`;
}

/** What is wrong or new with a camera: only what is known. */
const status = (c: Camera): string =>
  [c.online ? "" : "Offline", c.battery_low ? "Battery low" : "", c.motion_at ? `Motion ${ago(c.motion_at)}` : "", c.motion_on === false ? "Motion off" : ""].filter(Boolean).join(" · ");

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "", ...inside: Node[]): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  e.append(...inside);
  return e;
}
function button(cls: string, text: string, key: string, click: () => void): HTMLButtonElement {
  const b = el("button", `hv-btn${cls ? ` ${cls}` : ""}`, text);
  b.type = "button";
  b.dataset.key = `cam-${key}`;
  // Not `disabled`, which would drop the focus.
  b.addEventListener("click", () => b.getAttribute("aria-disabled") !== "true" && click());
  return b;
}
const say = (e: HTMLElement, text: string): void => {
  if (e.textContent !== text) e.textContent = text;
  e.hidden = !text;
};
const rest = (b: HTMLButtonElement, busy: boolean, busyText: string, text: string): void => {
  b.setAttribute("aria-disabled", String(busy));
  const now = busy ? busyText : text;
  if (b.textContent !== now) b.textContent = now;
};
/** Puts these in `parent` in this order, moving only what is out of place. */
function arrange(parent: Element, wanted: Element[]): void {
  for (const child of [...parent.children]) if (!wanted.includes(child)) child.remove();
  wanted.forEach((node, i) => parent.children[i] !== node && parent.insertBefore(node, parent.children[i] ?? null));
}

interface Tile {
  root: HTMLLIElement;
  name: HTMLElement;
  status: HTMLElement;
  view: HTMLElement;
  img: HTMLImageElement;
  note: HTMLElement;
  show: HTMLButtonElement;
  snap: HTMLButtonElement;
  watch: HTMLButtonElement;
  stop: HTMLButtonElement;
  hide: HTMLButtonElement;
  /** Its picture was asked to be shown. */
  shown: boolean;
  snapping: boolean;
  /** The picture's time the shown or coming picture is of. */
  of: number | null | undefined;
  /** Raised whenever what was asked for stops being wanted. */
  turn: number;
  url: string;
  said: string;
}

interface SystemPart {
  root: HTMLElement;
  name: HTMLElement;
  state: HTMLElement;
  change: HTMLButtonElement;
  row: HTMLElement;
  ask: HTMLElement;
  question: HTMLElement;
  no: HTMLButtonElement;
  grid: HTMLUListElement;
  busy: boolean;
}

interface Session {
  id: number;
  video: HTMLVideoElement;
  wait: HTMLElement;
  player: LiveVideo | null;
  /** The list asked for last when the app said the view had started: only later ones can end it. */
  from: number;
  since: number;
  /** Settles when the app has answered the request to watch. */
  asked: Promise<boolean>;
}

export class HomeCameras {
  readonly el = el("section", "hv-card hvc");
  /** Whether this build has cameras at all. */
  has = false;
  private on = false;
  private open = false;
  private data: Cameras | null = null;
  private asks = 0;
  private answered = 0;
  private askedAt = 0;
  private stale = true;
  private tiles = new Map<number, Tile>();
  private systems = new Map<number, SystemPart>();
  /** The system being asked about before it is disarmed. */
  private disarming: number | null = null;
  private leaving = false;
  /** Why the last thing asked for here failed, and why the list couldn't be read. */
  private failed = "";
  private lost = "";
  private idle = 0;
  private live: Session | null = null;
  /** Settles when the last live view is over. */
  private ending: Promise<unknown> = Promise.resolve();

  private note = el("p", "hvc-say");
  private out = el("div", "hvc-out");
  private trouble = el("div", "hvc-trouble");
  private troubleText = el("p", "hvc-say");
  private list = el("div", "hvc-systems");
  private foot = el("div", "hvc-foot");
  private leave: HTMLButtonElement;
  private leaveAsk: HTMLElement;

  constructor(private call: Call, ready: () => void) {
    this.note.setAttribute("role", "status");
    const signIn = button("hv-main", "Sign in", "in", () => void this.signIn());
    this.out.append(el("p", "hv-none", "Blink cameras, through Blink's own cloud. Unofficial: it can stop working, and Blink may restrict an account for it."), signIn);
    this.trouble.append(this.troubleText, button("", "Try again", "again", () => void this.signIn()));
    this.leave = button("hv-quiet", "Sign out", "leave", () => this.askLeave(true));
    this.leaveAsk = el(
      "div",
      "hv-pick",
      "",
      el("p", "hvc-say", "Sign out of Blink on this PC?"),
      button("", "Sign out", "leave-yes", () => void this.signOut()),
      button("hv-quiet", "Cancel", "leave-no", () => this.askLeave(false)),
    );
    this.foot.append(this.leave, this.leaveAsk);
    this.el.append(el("div", "hv-top", "", el("h2", "", "Cameras")), this.note, this.out, this.trouble, this.list, this.foot);
    // Any press here starts the 5 minutes again.
    this.el.addEventListener("click", () => this.wait(), true);
    this.draw();
    void call<string[]>("home_extras")
      .then((extras) => {
        this.has = extras.includes("cameras");
        if (this.has) ready();
      })
      .catch(() => {});
  }

  /** Whether the card belongs on the page. */
  get shown(): boolean {
    return this.has && this.on;
  }

  /** Whether Home can be seen, and whether the switch is on. Called often. */
  set(visible: boolean, on: boolean): void {
    this.on = on;
    const was = this.open;
    this.open = visible && this.shown;
    if (was && !this.open) {
      this.failed = "";
      this.putAway("Live view stopped when Home went out of sight.");
    }
    if (!this.open) return;
    if (this.stale || Date.now() - this.askedAt >= LIST_MS) void this.ask();
    this.draw();
  }

  /** The app says the list changed. */
  changed(): void {
    this.stale = true;
    if (this.open) void this.ask();
  }

  /** Closes a question. False when none was open. */
  cancel(): boolean {
    if (this.disarming == null && !this.leaving) return false;
    if (this.leaving) this.askLeave(false);
    else this.confirm(null);
    return true;
  }

  private async ask(): Promise<void> {
    const mine = ++this.asks;
    this.askedAt = Date.now();
    this.stale = false;
    try {
      const data = await this.call<Cameras>("home_cameras");
      if (mine < this.answered) return;
      this.answered = mine;
      this.lost = "";
      this.data = data;
      this.follow(mine);
    } catch (e) {
      // The last list stays up.
      this.lost = why(e);
    }
    this.draw();
  }

  /** Puts away what the new list no longer allows. */
  private follow(mine: number): void {
    const d = this.data!;
    if (d.state === "out") return this.putAway("Live view stopped because Blink is signed out.");
    const live = this.live;
    if (live && live.from && mine > live.from && d.watching !== live.id) {
      const over = Date.now() - live.since >= LIVE_MS - 5000;
      // Another camera named means another window's view, which is not this one's to stop.
      this.end(d.trouble ?? (over ? "Live view ends after 5 minutes." : "Live view ended."), d.watching == null);
    }
  }

  private wait(): void {
    clearTimeout(this.idle);
    this.idle = window.setTimeout(() => {
      this.putAway("Live view ends after 5 minutes.");
      this.draw();
    }, IDLE_MS);
  }

  /** Hides every picture, stops the live view and closes any question. */
  private putAway(said: string): void {
    const watched = this.live?.id;
    this.end(said);
    for (const [id, tile] of this.tiles) {
      this.drop(tile);
      if (id !== watched) tile.said = "";
    }
    this.disarming = null;
    this.leaving = false;
    this.draw();
  }

  /** Forgets one tile's picture. */
  private drop(tile: Tile): void {
    tile.turn++;
    tile.shown = false;
    tile.of = undefined;
    if (tile.url) URL.revokeObjectURL(tile.url);
    tile.url = "";
    tile.img.removeAttribute("src");
    tile.img.hidden = true;
  }

  private async picture(id: number, tile: Tile, at: number | null): Promise<void> {
    tile.of = at;
    const turn = ++tile.turn;
    try {
      const bytes = await this.call<ArrayBuffer>("home_camera_picture", { id });
      if (turn !== tile.turn) return;
      const old = tile.url;
      tile.url = URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
      tile.img.src = tile.url;
      tile.img.hidden = false;
      if (old) URL.revokeObjectURL(old);
      tile.said = "";
    } catch (e) {
      if (turn !== tile.turn) return;
      tile.said = why(e);
    }
    this.draw();
  }

  private async snap(id: number, tile: Tile): Promise<void> {
    tile.snapping = true;
    tile.said = "";
    this.draw();
    try {
      await this.call("home_camera_snap", { id });
      // Asked for again even if its time reads the same.
      tile.of = undefined;
    } catch (e) {
      tile.said = why(e);
    }
    tile.snapping = false;
    this.draw();
  }

  /** Ends the live view, if there is one. `tell` is false when the app has no view of ours to stop. */
  private end(said: string, tell = true): void {
    const live = this.live;
    if (!live) return;
    this.live = null;
    live.player?.stop();
    live.video.remove();
    live.wait.remove();
    const tile = this.tiles.get(live.id);
    if (tile) tile.said = said;
    const stop = () => this.call("home_camera_stop").catch(() => {});
    if (tell) {
      // Stopped at once, and again if the app only started it after that.
      const now = stop();
      this.ending = Promise.all([this.ending, now, live.asked.then((started) => (started && live.from === 0 ? stop() : null))]);
    }
    this.draw();
  }

  private async watch(id: number, tile: Tile): Promise<void> {
    this.end("");
    tile.said = "";
    const video = el("video");
    video.setAttribute("aria-label", `Live view of ${tile.name.textContent}`);
    const wait = el("p", "hvc-wait", "Starting. This can take up to two minutes.");
    wait.setAttribute("role", "status");
    video.addEventListener("playing", () => wait.remove());
    let answer: (started: boolean) => void = () => {};
    const live: Session = { id, video, wait, player: null, from: 0, since: Date.now(), asked: new Promise((r) => (answer = r)) };
    this.live = live;
    tile.view.append(video, wait);
    this.draw();
    tile.root.scrollIntoView({ block: "nearest" });
    let asked = false;
    try {
      await this.ending;
      const { playLive } = await import("./live-video");
      if (this.live !== live) return;
      live.player = playLive(video, (error) => {
        if (this.live === live) this.end(error);
      });
      if (this.live !== live) return;
      const push = (chunk: ArrayBuffer): void => live.player?.push(chunk);
      // The replay takes anything with an `onmessage`.
      const channel = "__TAURI_INTERNALS__" in window ? new (await import("@tauri-apps/api/core")).Channel<ArrayBuffer>() : { onmessage: push };
      channel.onmessage = push;
      if (this.live !== live) return;
      asked = true;
      await this.call("home_camera_watch", { id, video: channel });
      answer(true);
      if (this.live !== live) return;
      live.from = this.asks;
      // The app's word on what it is showing now, in case it ended while starting.
      void this.ask();
    } catch (e) {
      answer(false);
      // The app did not start it, so there is nothing of ours to stop.
      if (this.live === live) this.end(why(e), !asked);
    } finally {
      answer(false);
    }
  }

  private async arm(id: number, part: SystemPart, on: boolean): Promise<void> {
    this.disarming = null;
    part.busy = true;
    this.failed = "";
    this.draw();
    try {
      await this.call("home_cameras_arm", { system: id, on });
      const system = this.data?.systems.find((s) => s.id === id);
      if (system) system.armed = on;
    } catch (e) {
      this.failed = why(e);
    }
    part.busy = false;
    this.draw();
  }

  private confirm(id: number | null): void {
    const was = this.disarming;
    this.disarming = id;
    this.draw();
    const part = this.systems.get(id ?? was ?? -1);
    (id == null ? part?.change : part?.no)?.focus({ preventScroll: true });
    if (id != null) part?.ask.scrollIntoView({ block: "nearest" });
  }

  private askLeave(on: boolean): void {
    this.leaving = on;
    this.draw();
    (on ? this.leaveAsk.querySelector<HTMLElement>('[data-key="cam-leave-no"]') : this.leave)?.focus({ preventScroll: true });
    if (on) this.leaveAsk.scrollIntoView({ block: "nearest" });
  }

  private async signIn(): Promise<void> {
    this.failed = "";
    this.draw();
    try {
      await this.call("home_blink_sign_in");
    } catch (e) {
      this.failed = why(e);
      this.draw();
    }
  }

  private async signOut(): Promise<void> {
    this.failed = "";
    this.putAway("");
    try {
      await this.ending;
      await this.call("home_blink_sign_out");
    } catch (e) {
      this.failed = why(e);
    }
    this.changed();
    this.draw();
  }

  private draw(): void {
    const d = this.data;
    const signedOut = d?.state === "out";
    const failed = this.failed || this.lost;
    say(this.note, failed || (d ? "" : "Asking Blink…"));
    this.out.hidden = !signedOut;
    say(this.troubleText, d?.trouble ?? "");
    this.trouble.hidden = !d?.trouble;
    // Signed out there is nothing to try again but the sign-in above.
    this.trouble.querySelector("button")!.hidden = signedOut;
    this.list.hidden = !d || signedOut;
    this.foot.hidden = !d || signedOut;
    this.leave.hidden = this.leaving;
    this.leaveAsk.hidden = !this.leaving;

    const systems = signedOut ? [] : (d?.systems ?? []);
    const cameras = signedOut ? [] : (d?.cameras ?? []);
    for (const [id, tile] of this.tiles) {
      if (cameras.some((c) => c.id === id)) continue;
      if (this.live?.id === id) this.end("");
      this.drop(tile);
      this.tiles.delete(id);
    }
    for (const id of this.systems.keys()) if (!systems.some((s) => s.id === id)) this.systems.delete(id);
    arrange(
      this.list,
      systems.map((s) => {
        const part = this.systems.get(s.id) ?? this.systemPart(s.id);
        say(part.name, s.name);
        say(part.state, s.armed ? "Armed" : "Disarmed");
        const asking = this.disarming === s.id && s.armed;
        part.row.hidden = asking;
        part.ask.hidden = !asking;
        say(part.question, `Disarm ${s.name}? Motion won't be recorded.`);
        rest(part.change, part.busy, s.armed ? "Disarming…" : "Arming…", s.armed ? "Disarm" : "Arm");
        part.change.setAttribute("aria-label", `${part.change.textContent} ${s.name}`);
        arrange(
          part.grid,
          cameras.filter((c) => c.system === s.id).map((c) => this.drawTile(c)),
        );
        return part.root;
      }),
    );
    if (d && !signedOut && !cameras.length && !d.trouble) say(this.note, failed || "Blink lists no cameras.");
  }

  private drawTile(c: Camera): HTMLElement {
    const tile = this.tiles.get(c.id) ?? this.tile(c.id);
    const live = this.live?.id === c.id;
    const focused = tile.root.contains(document.activeElement);
    say(tile.name, c.name);
    say(tile.status, status(c));
    if (this.open && tile.shown && !live && !tile.snapping && tile.of !== c.picture_at) void this.picture(c.id, tile, c.picture_at);
    const up = tile.shown || live;
    tile.root.classList.toggle("watching", live);
    tile.view.hidden = !up;
    tile.img.hidden = live || !tile.url;
    tile.img.alt = `Latest picture from ${c.name}`;
    const taken = tile.shown && !live && tile.url && c.picture_at ? `Taken ${ago(c.picture_at)}` : "";
    say(tile.note, [taken, tile.said].filter(Boolean).join(" · "));
    tile.show.hidden = up;
    tile.snap.hidden = !up || live;
    tile.watch.hidden = !up || live;
    tile.stop.hidden = !live;
    tile.hide.hidden = !up;
    rest(tile.snap, tile.snapping, "Taking a picture…", "New picture");
    for (const b of [tile.show, tile.snap, tile.watch, tile.stop, tile.hide]) b.setAttribute("aria-label", `${b.textContent}, ${c.name}`);
    // A button that gave way hands the focus to the one in its place.
    const now = document.activeElement as HTMLElement | null;
    if (focused && now && (now.hidden || now === document.body)) [tile.stop, tile.hide, tile.show].find((b) => !b.hidden)?.focus({ preventScroll: true });
    return tile.root;
  }

  private tile(id: number): Tile {
    const press = (go: (tile: Tile) => void) => () => {
      go(t);
      this.draw();
    };
    const t: Tile = {
      root: el("li", "hvc-tile"),
      name: el("b"),
      status: el("span"),
      view: el("div", "hvc-view"),
      img: el("img"),
      note: el("p", "hvc-note"),
      show: button("", "Show picture", `show-${id}`, press((t) => {
        t.shown = true;
        t.said = "";
        t.hide.focus({ preventScroll: true });
      })),
      snap: button("", "New picture", `snap-${id}`, () => void this.snap(id, t)),
      watch: button("hv-main", "Watch live", `watch-${id}`, () => void this.watch(id, t)),
      stop: button("hv-main", "Stop", `stop-${id}`, press((t) => this.end(t.shown ? "" : "Live view stopped."))),
      hide: button("hv-quiet", "Hide", `hide-${id}`, press((t) => {
        if (this.live?.id === id) this.end("");
        this.drop(t);
        t.said = "";
      })),
      shown: false,
      snapping: false,
      of: undefined,
      turn: 0,
      url: "",
      said: "",
    };
    t.root.dataset.camera = String(id);
    t.view.append(t.img);
    t.root.append(el("div", "hvc-head", "", el("div", "hv-what", "", t.name, t.status), t.stop), t.view, t.note, el("div", "hv-pick", "", t.show, t.snap, t.watch, t.hide));
    this.tiles.set(id, t);
    return t;
  }

  private systemPart(id: number): SystemPart {
    const name = el("h3");
    const state = el("b");
    const question = el("p", "hvc-say");
    const change = button("", "Disarm", `arm-${id}`, () => {
      if (this.data?.systems.find((s) => s.id === id)?.armed) this.confirm(id);
      else void this.arm(id, part, true);
    });
    const no = button("hv-quiet", "Cancel", `no-${id}`, () => this.confirm(null));
    const row = el("div", "hvc-system", "", el("div", "hv-what", "", name, state), change);
    const ask = el("div", "hvc-system hv-pick", "", question, button("hv-main", "Disarm", `yes-${id}`, () => void this.arm(id, part, false)), no);
    const grid = el("ul", "hvc-grid");
    const part: SystemPart = { root: el("div", "hvc-part", "", row, ask, grid), name, state, change, row, ask, question, no, grid, busy: false };
    this.systems.set(id, part);
    return part;
  }
}
