// Sample Blink cameras for the replay backend: two systems, four cameras, test patterns and a short
// synthetic clip. Nothing here is real or reaches Blink. Only a dev server loads it.
//
// localStorage "mock.cameras" chooses "out" (signed out), "trouble" or "off" (a build without
// cameras). window.replayCameras is for qa/cameras-check.cjs.

import type { Camera, Cameras, CameraSystem } from "./home-cameras";
// ffmpeg -f lavfi -i testsrc2=size=480x270:rate=15 -f lavfi -i sine=frequency=330:sample_rate=22050 -t 12
//   -c:v libx264 -profile:v baseline -pix_fmt yuv420p -g 15 -b:v 110k -c:a aac -b:a 24k -f mpegts
import clip from "./replay-clip.bin?url";

const chosen = localStorage.getItem("mock.cameras");
const now = Math.floor(Date.now() / 1000);
const camera = (id: number, system: number, name: string, c: Partial<Camera> = {}): Camera => ({ id, system, name, mini: false, online: true, battery_low: false, motion_on: true, picture_at: now - 600, motion_at: null, ...c });

const replay = {
  /** Every command asked for, in order. */
  log: [] as string[],
  signedOut: chosen === "out",
  trouble: chosen === "trouble" ? "Blink didn't answer as expected." : (null as string | null),
  systems: [{ id: 1, name: "Front", armed: true }, { id: 2, name: "Cabin", armed: false }] as CameraSystem[],
  cameras: [
    camera(1, 1, "Porch", { motion_at: now - 12 * 60 }),
    camera(2, 1, "Hallway", { mini: true, battery_low: null, motion_on: false }),
    camera(3, 2, "Back gate", { battery_low: true, picture_at: now - 7200 }),
    camera(4, 2, "Workshop", { mini: true, battery_low: null, online: false, picture_at: now - 3 * 86_400 }),
  ],
  watching: null as number | null,
  /** A command named here fails with this, once. */
  fail: {} as Record<string, string>,
  /** The app ends the live view itself. */
  end: (): void => {},
  /** Something changed behind the page's back. */
  changed: (): void => {},
  /** A window covers the desktop, or goes. */
  cover: (_covered: boolean): void => {},
};
(globalThis as { replayCameras?: typeof replay }).replayCameras = replay;

let feeding = 0;
const pause = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

function pattern(id: number, turn: number): Promise<ArrayBuffer> {
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 360;
  const g = canvas.getContext("2d")!;
  ["#d0d0d0", "#a8a8a8", "#808080", "#585858", "#303030"].forEach((c, i) => {
    g.fillStyle = c;
    g.fillRect(i * 128, 0, 128, 300);
  });
  g.fillStyle = "#000000";
  g.fillRect(0, 300, 640, 60);
  g.strokeStyle = "#ffffff";
  g.lineWidth = 4;
  g.beginPath();
  g.arc(320, 150, 100, 0, Math.PI * 2);
  g.stroke();
  g.fillStyle = "#ffffff";
  g.font = "28px sans-serif";
  g.fillText(`Test pattern ${id}.${turn}`, 20, 340);
  return new Promise((done) => canvas.toBlob((b) => void b!.arrayBuffer().then(done), "image/jpeg", 0.8));
}

const taken = new Map<number, number>();

export async function replayCameras<T>(cmd: string, args: Record<string, unknown>, emit: (event: string, payload: unknown) => void): Promise<T> {
  if (cmd === "home_extras") return (chosen === "off" ? [] : ["cameras"]) as T;
  replay.log.push(cmd);
  const changed = (): void => emit("home-cameras-changed", null);
  replay.changed = changed;
  replay.cover = (covered) => emit("wallpaper-active", !covered);
  replay.end = () => {
    clearInterval(feeding);
    replay.watching = null;
    changed();
  };
  const failure = replay.fail[cmd];
  if (failure) {
    delete replay.fail[cmd];
    await pause(100);
    throw new Error(failure);
  }
  const found = replay.cameras.find((c) => c.id === args.id);
  switch (cmd) {
    case "home_cameras": {
      const state: Cameras["state"] = replay.signedOut ? "out" : replay.trouble ? "trouble" : "ready";
      const lists = replay.signedOut ? { systems: [], cameras: [] } : { systems: replay.systems, cameras: replay.cameras };
      return structuredClone({ state, trouble: replay.trouble, ...lists, watching: replay.watching } satisfies Cameras) as T;
    }
    case "home_camera_picture":
      await pause(150);
      return (await pattern(found!.id, taken.get(found!.id) ?? 1)) as T;
    case "home_camera_snap":
      await pause(900);
      taken.set(found!.id, (taken.get(found!.id) ?? 1) + 1);
      found!.picture_at = Math.floor(Date.now() / 1000);
      changed();
      return undefined as T;
    case "home_cameras_arm":
      await pause(700);
      replay.systems.find((s) => s.id === args.system)!.armed = args.on as boolean;
      changed();
      return undefined as T;
    case "home_camera_watch": {
      if (replay.watching != null) throw new Error("A live view is already open.");
      replay.watching = found!.id;
      const video = args.video as { onmessage: (chunk: ArrayBuffer) => void };
      const bytes = await (await fetch(clip)).arrayBuffer();
      await pause(400);
      if (replay.watching !== found!.id) throw new Error("The live view was stopped.");
      changed();
      // Handed over as it would arrive: a quarter second at a time, after a wait for the camera.
      const step = Math.ceil(bytes.byteLength / 48 / 188) * 188;
      let at = 0;
      let beats = 0;
      clearInterval(feeding);
      feeding = window.setInterval(() => {
        if (++beats < 6 || at >= bytes.byteLength) return;
        video.onmessage(bytes.slice(at, (at += step)));
      }, 250);
      return undefined as T;
    }
    case "home_camera_stop":
      if (replay.watching != null) replay.end();
      return undefined as T;
    case "home_blink_sign_in":
      await pause(300);
      replay.signedOut = false;
      replay.trouble = null;
      changed();
      return undefined as T;
    case "home_blink_sign_out":
      await pause(200);
      replay.end();
      replay.signedOut = true;
      replay.trouble = null;
      changed();
      return undefined as T;
    default:
      throw new Error(`mock: unknown command ${cmd}`);
  }
}
