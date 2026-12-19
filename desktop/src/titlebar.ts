// The app's own title bar on Windows. The system one is turned off there
// (src-tauri/tauri.windows.conf.json), so the header doubles as it: dragging the header moves the
// window, double-clicking it maximizes, and three buttons at its right end minimize, maximize and
// close. macOS keeps its native title bar, and a plain browser (the replay backend) has no window
// to control, so neither gets the buttons.

import { getCurrentWindow } from "@tauri-apps/api/window";

const ICONS = {
  minimize: `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 5.5h8"/></svg>`,
  maximize: `<svg viewBox="0 0 10 10" aria-hidden="true"><rect x="1.5" y="1.5" width="7" height="7"/></svg>`,
  // Two overlapping squares: the window is maximized and this puts it back.
  restore: `<svg viewBox="0 0 10 10" aria-hidden="true"><rect x="1.5" y="3" width="5.5" height="5.5"/><path d="M3.5 3V1.5H8.5V6.5H7"/></svg>`,
  close: `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1.5 1.5l7 7M8.5 1.5l-7 7"/></svg>`,
};

export function mountTitlebar(header: HTMLElement, controls: HTMLElement): void {
  if (!("__TAURI_INTERNALS__" in window) || !navigator.userAgent.includes("Windows")) return;
  const win = getCurrentWindow();

  controls.innerHTML = `
    <button type="button" data-act="minimize" aria-label="Minimize" title="Minimize">${ICONS.minimize}</button>
    <button type="button" data-act="maximize" aria-label="Maximize" title="Maximize">${ICONS.maximize}</button>
    <button type="button" data-act="close" aria-label="Close" title="Close">${ICONS.close}</button>`;
  controls.hidden = false;
  header.classList.add("own-chrome");

  const maximize = controls.querySelector<HTMLButtonElement>('[data-act="maximize"]')!;
  async function syncMaximize(): Promise<void> {
    const on = await win.isMaximized();
    maximize.innerHTML = on ? ICONS.restore : ICONS.maximize;
    maximize.title = on ? "Restore" : "Maximize";
    maximize.setAttribute("aria-label", maximize.title);
    // A maximized window has no corners to round.
    document.documentElement.classList.toggle("maximized", on);
  }

  controls.addEventListener("click", (e) => {
    const act = (e.target as Element).closest<HTMLElement>("[data-act]")?.dataset.act;
    if (act === "minimize") void win.minimize();
    else if (act === "maximize") void win.toggleMaximize();
    else if (act === "close") void win.close();
  });
  // The window can report its old state for a moment while it is still changing size, so look
  // once on the event and once more after it settles.
  void win.onResized(() => {
    void syncMaximize();
    setTimeout(() => void syncMaximize(), 200);
  });
  void syncMaximize();
}
