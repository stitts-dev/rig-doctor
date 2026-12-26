// Desktop wallpaper section: one setting that puts the globe on the Windows desktop, behind the
// icons. The backend (src-tauri/src/wallpaper.rs) owns the window; this file only shows and flips
// the setting. Hidden where wallpaper mode isn't built (macOS, Linux, the replay backend).

import type { Backend } from "./backend";

export interface WallpaperStatus {
  /** False where wallpaper mode isn't built: every OS but Windows. */
  supported: boolean;
  /** The setting. */
  on: boolean;
  /** The globe is on the desktop right now. */
  showing: boolean;
}

/** The setting, for the menu that also shows it. */
export interface WallpaperSwitch {
  /** Whether this PC can show the wallpaper, known after the first look. */
  supported: Promise<boolean>;
  on: () => boolean;
  toggle: () => void;
}

/** The backend acts on the setting within a second; look again after that to show the result. */
const SETTLE_MS = 2500;

/** `changed` runs whenever the setting is read or flipped. */
export function mountWallpaperMode(api: Backend, root: HTMLElement, changed: () => void): WallpaperSwitch {
  root.innerHTML = `
    <div class="label"><span>Desktop wallpaper</span><span class="num" data-state></span></div>
    <button class="btn" type="button" aria-pressed="false" data-toggle>Show globe on desktop</button>
    <div class="foot" data-foot></div>`;
  const state = root.querySelector<HTMLElement>("[data-state]")!;
  const toggle = root.querySelector<HTMLButtonElement>("[data-toggle]")!;
  const foot = root.querySelector<HTMLElement>("[data-foot]")!;
  let last: WallpaperStatus = { supported: false, on: false, showing: false };
  let busy = false;

  function show(s: WallpaperStatus, error?: string): void {
    root.hidden = !s.supported;
    state.textContent = s.showing ? "Showing" : s.on ? "Starting" : "Off";
    toggle.setAttribute("aria-pressed", String(s.on));
    toggle.textContent = s.on ? "Globe is on the desktop" : "Show globe on desktop";
    toggle.disabled = busy;
    changed();
    foot.textContent = error ?? (s.on ? "Draws only while the desktop is showing. It stops when a window or a game covers it." : "Puts the live globe behind your desktop icons while Rig Doctor is open.");
  }

  async function refresh(): Promise<void> {
    if (busy) return;
    try {
      last = await api.call<WallpaperStatus>("wallpaper_status");
      show(last);
    } catch {
      // No such command (the replay backend) or it failed: nothing to offer.
      root.hidden = true;
    }
  }

  async function flip(): Promise<void> {
    if (busy) return;
    busy = true;
    toggle.disabled = true;
    try {
      last = await api.call<WallpaperStatus>("wallpaper_set", { on: !last.on });
      busy = false;
      show(last);
      setTimeout(() => void refresh(), SETTLE_MS);
    } catch (e) {
      busy = false;
      show(last, String(e));
    }
  }
  toggle.addEventListener("click", () => void flip());

  window.addEventListener("focus", () => void refresh());
  return { supported: refresh().then(() => last.supported), on: () => last.on, toggle: () => void flip() };
}
