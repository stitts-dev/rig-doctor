// Tarkov's maps for the mini screen: which picture each one is, and where a place in the game falls
// on it. The geometry is from tarkov.dev's own map list (github.com/the-hideout/tarkov-dev, MIT). The
// pictures are not part of this app: they are fetched from tarkov.dev when a map is first opened.
import { invoke } from "@tauri-apps/api/core";

/** Two opposite corners in the game's metres, [x, z]. */
type Corners = [[number, number], [number, number]];

interface Geometry {
  /** How far the picture is turned from the game's axes, in degrees. */
  turn: number;
  corners: Corners;
  /** Floors by name, each a group in the drawing or a tile folder. The first is the ground. */
  floors: [string, string][];
  /** A drawing's file name. */
  file?: string;
  /** For maps that exist only as tiles: the set, the size of the whole map at zoom 0, and
   *  [scale, x offset, y offset] from turned metres to it. */
  tiles?: { set: string; size: number; at: [number, number, number] };
}

const GROUND: [string, string] = ["Ground", "Ground_Level"];
const UNDER: [string, string] = ["Underground", "Underground_Level"];

const MAPS: Record<string, Geometry> = {
  Streets: { file: "StreetsOfTarkov", turn: 180, corners: [[323, -295], [-280, 532]], floors: [GROUND, ["2nd floor", "Second_Floor"], ["3rd floor", "Third_Floor"], ["4th floor", "Fourth_Floor"], ["5th floor", "Fifth_Floor"], UNDER] },
  "Ground Zero": { file: "GroundZero", turn: 180, corners: [[249, -124], [-99, 364]], floors: [GROUND, ["2nd floor", "Second_Floor"], ["3rd floor", "Third_Floor"], ["Garage", "Underground_Level"]] },
  Customs: { file: "Customs", turn: 180, corners: [[698, -307], [-372, 237]], floors: [GROUND, ["2nd floor", "Second_Floor"], ["3rd floor", "Third_Floor"], UNDER] },
  Factory: { file: "Factory", turn: 90, corners: [[77, -64.5], [-65.5, 67.4]], floors: [["Ground", "Ground_Floor"], ["2nd floor", "Second_Floor"], ["3rd floor", "Third_Floor"], ["Tunnels", "Basement"]] },
  Interchange: { file: "Interchange", turn: 180, corners: [[598, -442], [-433, 426]], floors: [GROUND, ["2nd floor", "First_Floor"], ["3rd floor", "Second_Floor"]] },
  Lighthouse: { file: "Lighthouse", turn: 180, corners: [[515, -998], [-545, 725]], floors: [GROUND] },
  Reserve: { file: "Reserve", turn: 180, corners: [[289, -274], [-303, 272]], floors: [GROUND, ["Bunkers", "Bunkers"]] },
  Shoreline: { file: "Shoreline", turn: 180, corners: [[504, -415], [-1056, 618]], floors: [GROUND, ["2nd floor", "Second_Floor"], ["3rd floor", "Third_Floor"], UNDER] },
  Terminal: { file: "Terminal", turn: 180, corners: [[463, -580], [-433, 475]], floors: [GROUND] },
  Woods: { file: "Woods", turn: 180, corners: [[646, -914], [-761, 442]], floors: [GROUND] },
  "The Lab": { tiles: { set: "labs_v4", size: 175, at: [0.575, 281.2, 193.7] }, turn: 270, corners: [[-80, -477], [-287, -193]], floors: [["Main level", "1st"], ["Second level", "2nd"], ["Technical", "technical"]] },
  Labyrinth: { tiles: { set: "labyrinth", size: 256, at: [2.115, 85.5, 128] }, turn: 270, corners: [[-52, -37], [53, 76]], floors: [["Ground", "main"]] },
  Icebreaker: {
    tiles: { set: "icebreaker", size: 256, at: [1.4151464897733554, 30.99170812603648, 128.35378662244335] },
    turn: 180,
    corners: [[21.9, -90.7], [-22.1, 90.2]],
    floors: [["Infirmary", "0_infirmary"], ["Helipad", "1_helipad"], ["Gym, canteen", "2_gym_canteen"], ["Archives", "3_archives"], ["Conference room", "4_conference_room"], ["Cabins", "5_cabins"], ["Officers' deck", "6_officers_deck"], ["Bridge", "8_bridge"], ["Bridge roof", "9_bridge_roof"], ["Engine room", "-3_engine_room"], ["Fuel pumps", "-2_fuel_pumps"], ["Storage", "-1_storage_security"]],
  },
};

/** A place turned to the picture's axes: x to the right, y down. */
function turned(turn: number, x: number, z: number): [number, number] {
  const a = (turn * Math.PI) / 180;
  return [x * Math.cos(a) - z * Math.sin(a), -(x * Math.sin(a) + z * Math.cos(a))];
}

function frame(g: Geometry): { left: number; top: number; w: number; h: number } {
  const [a, b] = g.corners.map(([x, z]) => turned(g.turn, x, z));
  const [left, top] = [Math.min(a[0], b[0]), Math.min(a[1], b[1])];
  return { left, top, w: Math.abs(a[0] - b[0]), h: Math.abs(a[1] - b[1]) };
}

/** The map's width over its height, or null when there is no map to show. */
export function shape(map: string): number | null {
  const g = MAPS[map];
  if (!g) return null;
  const f = frame(g);
  return f.w / f.h;
}

/** Where a place falls on the picture, each from 0 to 1. */
export function place(map: string, x: number, z: number): [number, number] {
  const g = MAPS[map];
  const f = frame(g);
  const [px, py] = turned(g.turn, x, z);
  return [(px - f.left) / f.w, (py - f.top) / f.h];
}

export function floorName(map: string, floor: number): string {
  const floors = MAPS[map].floors;
  return floors.length > 1 ? floors[floor % floors.length][0] : "";
}

/** Whether the picture is a photo of the place, which is darker than a drawing. */
export const photo = (map: string): boolean => !!MAPS[map]?.tiles;

/** Each picture asked for, by name. A failed one is asked for again next time. */
const pictures = new Map<string, Promise<Blob>>();
function picture(name: string, type: string): Promise<Blob> {
  let p = pictures.get(name);
  if (!p) {
    p = invoke<ArrayBuffer>("tarkov_picture", { name }).then((b) => new Blob([b], { type }));
    pictures.set(name, p);
    p.catch(() => pictures.delete(name));
  }
  return p;
}

const urls = new Map<string, string>();

/** An item's icon as an address an <img> can show. */
export async function icon(id: string): Promise<string> {
  const name = `icon/${id}`;
  const blob = await picture(name, "image/webp");
  if (!urls.has(name)) urls.set(name, URL.createObjectURL(blob));
  return urls.get(name)!;
}

/** The drawing with one floor on it, over a faint ground. Shown as an image, so nothing in it can run. */
async function drawn(g: Geometry, floor: string): Promise<Blob> {
  const text = await (await picture(`map/${g.file}`, "image/svg+xml")).text();
  const doc = new DOMParser().parseFromString(text, "image/svg+xml");
  const svg = doc.documentElement;
  if (svg.nodeName !== "svg") throw new Error("not a drawing");
  const ground = g.floors[0][1];
  for (const part of [...svg.children]) {
    if (part.tagName !== "g" || part.id === floor) continue;
    if (part.id === ground) part.setAttribute("opacity", "0.3");
    else part.remove();
  }
  const f = frame(g);
  // Some have no size of their own, and an image without one is drawn small and blurred.
  svg.setAttribute("width", String(Math.round(2400 * Math.min(1, f.w / f.h))));
  svg.setAttribute("height", String(Math.round(2400 * Math.min(1, f.h / f.w))));
  svg.setAttribute("preserveAspectRatio", "none");
  return new Blob([new XMLSerializer().serializeToString(doc)], { type: "image/svg+xml" });
}

/** The tiles of one floor, put together and cut to the map's corners. */
async function tiled(g: Geometry, floor: string): Promise<Blob> {
  const { set, size, at } = g.tiles!;
  const zoom = 3;
  const n = 2 ** zoom;
  const px = 256 * n;
  const f = frame(g);
  const [scale, dx, dy] = at;
  const unit = px / size;
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(f.w * scale * unit);
  canvas.height = Math.round(f.h * scale * unit);
  const c = canvas.getContext("2d")!;
  const [ox, oy] = [(f.left * scale + dx) * unit, (f.top * scale + dy) * unit];
  let got = 0;
  const jobs: Promise<void>[] = [];
  for (let x = 0; x < n; x++) {
    for (let y = 0; y < n; y++) {
      const [left, top] = [x * 256 - ox, y * 256 - oy];
      if (left + 256 <= 0 || top + 256 <= 0 || left >= canvas.width || top >= canvas.height) continue;
      jobs.push(
        picture(`${set}/${floor}/${zoom}/${x}/${y}`, "image/png")
          .then((b) => createImageBitmap(b))
          .then((b) => {
            c.drawImage(b, left, top);
            got++;
          })
          // Empty corners of a map have no tile.
          .catch(() => {}),
      );
    }
  }
  await Promise.all(jobs);
  if (!got) throw new Error("no tiles");
  return new Promise((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error("no picture")))));
}

/** One floor of a map as an address an <img> can show. */
export async function floorPicture(map: string, floor: number): Promise<string> {
  const g = MAPS[map];
  const [, part] = g.floors[floor % g.floors.length];
  const name = `floor/${map}/${part}`;
  const have = urls.get(name);
  if (have) return have;
  const url = URL.createObjectURL(await (g.file ? drawn(g, part) : tiled(g, part)));
  urls.set(name, url);
  return url;
}
