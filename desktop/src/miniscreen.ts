// Mini screen section: says whether a small extra display is showing the panel, and holds the one
// setting it has, starting with Windows. The backend (src-tauri/src/panel.rs) finds the display,
// draws the panel and owns the Windows startup entry; this file only shows and flips it.
//
// The section stays hidden where the panel can't exist (macOS, Linux, the replay backend) and on
// PCs that have no such display and never turned the setting on, so nobody sees a control for
// hardware they don't own.

import type { Backend } from "./backend";

export interface PanelStatus {
  /** False where the panel isn't built: every OS but Windows. */
  supported: boolean;
  /** A small extra display is plugged in and the panel is on it. */
  display: boolean;
  /** Windows starts the app at sign-in. */
  autostart: boolean;
  /** False in a dev build, which can't be started at sign-in. */
  can_autostart: boolean;
}

export interface MiniScreenUi {
  refresh: () => Promise<void>;
}

/** How often the section looks again while the window is open: a display can be plugged in at any time. */
const REFRESH_MS = 15_000;

export function mountMiniScreen(api: Backend, root: HTMLElement): MiniScreenUi {
  root.innerHTML = `
    <div class="label"><span>Mini screen</span><span class="num" data-state></span></div>
    <button class="btn" type="button" aria-pressed="false" data-toggle>Start with Windows</button>
    <div class="foot" data-foot></div>`;
  const state = root.querySelector<HTMLElement>("[data-state]")!;
  const toggle = root.querySelector<HTMLButtonElement>("[data-toggle]")!;
  const foot = root.querySelector<HTMLElement>("[data-foot]")!;
  let busy = false;

  function show(s: PanelStatus, error?: string): void {
    root.hidden = !s.supported || (!s.display && !s.autostart);
    state.textContent = s.display ? "Showing" : "No display";
    toggle.setAttribute("aria-pressed", String(s.autostart));
    toggle.textContent = s.autostart ? "Starts with Windows" : "Start with Windows";
    // Turning it off always works; turning it on needs the installed app.
    toggle.disabled = busy || (!s.autostart && !s.can_autostart);
    foot.textContent =
      error ??
      (s.autostart
        ? "Rig Doctor opens minimized when you sign in, so the panel is always up."
        : s.can_autostart
          ? "The panel shows only while Rig Doctor is open."
          : "The panel shows only while Rig Doctor is open. Starting with Windows needs the installed app, not a dev build.");
  }

  let last: PanelStatus = { supported: false, display: false, autostart: false, can_autostart: false };

  async function refresh(): Promise<void> {
    if (busy) return;
    try {
      last = await api.call<PanelStatus>("panel_status");
      show(last);
    } catch {
      // No such command (the replay backend) or it failed: nothing to offer.
      root.hidden = true;
    }
  }

  toggle.addEventListener("click", async () => {
    if (busy) return;
    busy = true;
    toggle.disabled = true;
    try {
      last = await api.call<PanelStatus>("panel_set_autostart", { on: !last.autostart });
      busy = false;
      show(last);
    } catch (e) {
      busy = false;
      show(last, String(e));
    }
  });

  window.addEventListener("focus", () => void refresh());
  setInterval(() => void refresh(), REFRESH_MS);
  void refresh();
  return { refresh };
}
