// Update notice: appears at the top of the side panel only when a newer version has been found,
// and holds the one button that installs it. The backend (src-tauri/src/update.rs) finds the
// update, checks its signature and runs the installer; this file shows what it reports.
//
// Most people never see it: an app that started with Windows and sits in the background updates
// by itself. The notice is for when the window is open, so the restart is the user's choice.

import type { Backend } from "./backend";

export interface UpdateStatus {
  /** False for dev builds and systems without in-app updates. */
  supported: boolean;
  current: string;
  /** The newer version found, if any. */
  available: string | null;
  /** The first line of its release notes. */
  notes: string | null;
  installing: boolean;
  /** Why it isn't installing right now: a game is running. */
  held: string | null;
  /** Why the last install failed. */
  error: string | null;
}

/** How often the notice looks again while the window is open. The backend asks GitHub far less often. */
const REFRESH_MS = 60_000;

export function mountUpdate(api: Backend, root: HTMLElement): void {
  root.innerHTML = `
    <div class="label"><span>Update</span><span class="num" data-version></span></div>
    <button class="btn" type="button" data-install>Update and restart</button>
    <div class="foot" data-foot></div>`;
  const version = root.querySelector<HTMLElement>("[data-version]")!;
  const button = root.querySelector<HTMLButtonElement>("[data-install]")!;
  const foot = root.querySelector<HTMLElement>("[data-foot]")!;
  let busy = false;

  function show(s: UpdateStatus, error?: string): void {
    root.hidden = !s.supported || !s.available;
    version.textContent = s.available ? `${s.current} → ${s.available}` : "";
    const working = busy || s.installing;
    button.textContent = working ? "Updating…" : "Update and restart";
    button.disabled = working || !!s.held;
    foot.textContent = error ?? s.error ?? s.held ?? s.notes ?? "Your relay and settings are kept. The app restarts once.";
  }

  let last: UpdateStatus | null = null;

  async function refresh(): Promise<void> {
    if (busy) return;
    try {
      last = await api.call<UpdateStatus>("update_status");
      show(last);
    } catch {
      // No such command (the replay backend): nothing to offer.
      root.hidden = true;
    }
  }

  button.addEventListener("click", async () => {
    if (busy || !last) return;
    busy = true;
    show(last);
    try {
      // On success the app exits as the installer takes over, so this rarely returns.
      last = await api.call<UpdateStatus>("update_install");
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
}
