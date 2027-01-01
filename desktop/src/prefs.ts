// What the menu's switches were last set to. One set for the wallpaper, the app's window and the
// mini screen, kept between launches.
import type { Layer } from "./globe-extras";
import type { SpaceLayer } from "./space";

export type Switch = Layer | SpaceLayer | "route" | "models" | "agents" | "devices" | "cameras" | "said";
export type Prefs = Record<Switch | "spin", boolean>;

// ".2": the cables now start off, so settings kept from before start over.
export const PREFS = "wallpaper.prefs.2";

/** Each layer, and whether the wallpaper's globe turns. */
export function readPrefs(): Prefs {
  const prefs: Prefs = { towers: true, route: true, history: true, beacons: true, cables: false, daylight: true, satellites: true, models: true, orbits: true, moon: true, launches: true, regions: true, agents: true, devices: true, cameras: true, said: true, spin: true };
  try {
    const saved = JSON.parse(localStorage.getItem(PREFS) ?? "{}") as Record<string, unknown>;
    for (const k of Object.keys(prefs) as (keyof Prefs)[]) if (typeof saved[k] === "boolean") prefs[k] = saved[k] as boolean;
  } catch {
    // Unreadable settings: everything stays on.
  }
  return prefs;
}
