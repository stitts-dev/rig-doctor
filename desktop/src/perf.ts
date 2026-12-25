// Performance settings, shared by the app's window and the desktop wallpaper. The switches are in the
// app's Performance section. Both windows keep them in the same storage, so a change in one reaches
// the other by the browser's own "storage" event.

import { capFrames } from "./frames";
import type { RouteGlobe } from "./globe";

const KEY = "rd.perf";

export interface Perf {
  /** The wallpaper at 60 frames a second instead of 30. */
  wallpaper60: boolean;
  /** The app's globe at the screen's own rate instead of 60. */
  appFull: boolean;
  /** Every pixel of a scaled display, or one per scaled pixel. */
  fullRes: boolean;
}

const DEFAULTS: Perf = { wallpaper60: false, appFull: false, fullRes: true };

export function readPerf(): Perf {
  const p = { ...DEFAULTS };
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, unknown>;
    for (const k of Object.keys(p) as (keyof Perf)[]) if (typeof saved[k] === "boolean") p[k] = saved[k] as boolean;
  } catch {
    // Unreadable settings: the defaults hold.
  }
  return p;
}

/** What drawing goes by: frames a second (0: the screen's own rate), pixels per CSS pixel, and how fast a dragged view settles. */
export interface Drawing {
  fps: number;
  ratio: number;
  damping: number;
}

export function drawingFor(where: "app" | "wallpaper", p: Perf): Drawing {
  const fps = where === "wallpaper" ? (p.wallpaper60 ? 60 : 30) : p.appFull ? 0 : 60;
  return {
    fps,
    ratio: p.fullRes ? Math.min(2, devicePixelRatio) : Math.min(1, devicePixelRatio),
    // The glide after a drag is set per frame: twice the damping at half the frames feels the same.
    damping: fps === 30 ? 0.07 : 0.035,
  };
}

/** Applies the settings to a page's globe now and on every change, made here or in the other window. */
export function followPerf(where: "app" | "wallpaper", globe: RouteGlobe, also?: (d: Drawing) => void): void {
  const apply = (): void => {
    const d = drawingFor(where, readPerf());
    capFrames(d.fps);
    globe.setDrawing(d.ratio, d.damping);
    also?.(d);
  };
  apply();
  window.addEventListener("storage", (e) => e.key === KEY && apply());
  window.addEventListener(KEY, apply);
}

/** The Performance section of the app's settings. `wallpaper`: whether this PC can show the wallpaper at all. */
export function mountPerf(root: HTMLElement, wallpaper: Promise<boolean>): void {
  const rows: [keyof Perf, string, string][] = [
    ["wallpaper60", "Smoother wallpaper", "60 frames a second. Off: 30, for about half the work."],
    ["appFull", "Match screen refresh rate", "In this window. Off: at most 60 frames a second."],
    ["fullRes", "Full resolution", "On a scaled display, off draws fewer pixels and looks softer."],
  ];
  root.innerHTML = `
    <div class="label"><span>Performance</span></div>
    ${rows.map(([k, name, foot]) => `<div data-row="${k}"><button class="switch" type="button" role="switch" data-perf="${k}" aria-describedby="perf-${k}"><span class="box"></span>${name}</button><div class="foot" id="perf-${k}">${foot}</div></div>`).join("")}`;
  const show = (): void => {
    const p = readPerf();
    for (const b of root.querySelectorAll<HTMLElement>("[data-perf]")) b.setAttribute("aria-checked", String(p[b.dataset.perf as keyof Perf]));
  };
  root.addEventListener("click", (e) => {
    const k = (e.target as HTMLElement).closest<HTMLElement>("[data-perf]")?.dataset.perf as keyof Perf | undefined;
    if (!k) return;
    const p = readPerf();
    p[k] = !p[k];
    try {
      localStorage.setItem(KEY, JSON.stringify(p));
    } catch {
      return; // Can't be kept, so it isn't changed either.
    }
    // "storage" only reaches the other windows.
    window.dispatchEvent(new Event(KEY));
    show();
  });
  const row = root.querySelector<HTMLElement>('[data-row="wallpaper60"]')!;
  row.hidden = true;
  void wallpaper.then((can) => (row.hidden = !can));
  show();
}
