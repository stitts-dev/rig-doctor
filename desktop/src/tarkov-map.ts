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

/** Heights a floor covers, from and up to, and the parts of the map where that is so, each by two
 *  opposite corners. With no parts, it is so everywhere. */
type Reach = [from: number, to: number, parts?: Corners[]];

/** Which heights belong to a floor other than the first, by its group or folder. From the same list. */
const REACH: Record<string, Record<string, Reach[]>> = {
  Streets: {
    Second_Floor: [[10, 15], [5, 10, [[[-190, 222], [-162, 237.5]]]]],
    Third_Floor: [[15, 20]],
    Fourth_Floor: [[20, 25]],
    Fifth_Floor: [[25, Infinity]],
    Underground_Level: [[-Infinity, -6], [-Infinity, 0, [[[-13, -16], [28, 33]]]], [-Infinity, 2, [[[151, 344], [275, 418]]]]],
  },
  "Ground Zero": {
    Second_Floor: [[28, 32.3], [26, 31, [[[98, 216], [91, 228]]]]],
    Third_Floor: [[32.3, Infinity]],
    Underground_Level: [[-Infinity, 21, [[[117, -100], [43, 190]], [[143, 49], [117, 80]]]]],
  },
  Customs: {
    Second_Floor: [
      [2.7, 6.5, [[[243, 190], [165, 125]], [[116, -83], [72, -170]], [[356, -30], [341, -84]], [[334, -52], [321, -59]], [[589, 10], [577, -1]], [[580, -104], [532, -134]], [[625, -120], [599, -139]]]],
      [5.7, Infinity, [[[580, -104], [532, -134]], [[-199, -90], [-223, -131]], [[239, 3], [169, -160]], [[336, -56], [316, -95]], [[584, -46], [556, -92]], [[93, 0], [65, -22]]]],
      [14, 15, [[[497, -44], [450, -90]]]],
      [3.9, 7.6, [[[73, 57], [22, -38]]]],
      [4.4, 6.5, [[[119, -57], [100, -42]]]],
      [4.6, 7.9, [[[279, -79], [246, -1.4]]]],
    ],
    Third_Floor: [[5.7, Infinity, [[[243, 190], [165, 125]]]], [7.7, 11.3, [[[73, -73], [22, -38]]]], [6.7, 11.6, [[[126, -64], [88, -35]]]], [8, 11.1, [[[279, -79], [246, -1.4]]]]],
    Underground_Level: [[-Infinity, 0.5, [[[635, -137], [620, -125]], [[473, -122], [458, -110]], [[314, -173], [308, -184]], [[349, -88], [323, -32]], [[219, -158], [193, -137]], [[122, -61], [88, -40]]]]],
  },
  Factory: { Second_Floor: [[3, 6]], Third_Floor: [[6, Infinity]], Basement: [[-Infinity, -1]] },
  Interchange: { First_Floor: [[25, 34, [[[120, 218], [-222, -327]]]]], Second_Floor: [[34, Infinity, [[[120, 218], [-222, -327]]]]] },
  Reserve: {
    Bunkers: [
      [-Infinity, -7.27, [[[128, -208], [18, -33]], [[-46, -42], [-176, 127]]]],
      [-Infinity, -12, [[[-40, 124], [-124, 189]]]],
      [-Infinity, 18, [[[23, 173], [-65, 189]]]],
      [-7.27, -3.2, [[[74, -196], [19, -149]]]],
      [-11, -4.6, [[[-246, -79], [-274, -53]], [[238, -26], [126, 45]]]],
    ],
  },
  Shoreline: { Second_Floor: [[-1, 2]], Third_Floor: [[2, Infinity]], Underground_Level: [[-Infinity, -5, [[[-137, -68], [-237, -104]], [[-234, -134], [-268, -163]]]]] },
  "The Lab": { "2nd": [[3, Infinity, [[[-101, -422], [-271, -270]]]]], technical: [[-Infinity, -0.9]] },
  Icebreaker: {
    "1_helipad": [[20.8, 23.5]],
    "2_gym_canteen": [[23.5, 26.4]],
    "3_archives": [[26.4, 29.1]],
    "4_conference_room": [[29.1, 31.6]],
    "5_cabins": [[31.6, 34.4]],
    // The blocked stairs above it have no picture here.
    "6_officers_deck": [[34.4, 39.8]],
    "8_bridge": [[39.8, 43]],
    "9_bridge_roof": [[43, Infinity]],
    "-3_engine_room": [[-Infinity, 12.9]],
    "-2_fuel_pumps": [[12.9, 15.6]],
    "-1_storage_security": [[15.6, 18.2]],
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

/** Which way someone faces on the picture, in degrees clockwise from up. `turn` is from the game's z
 *  axis towards its x axis. */
export function heading(map: string, turn: number): number {
  const a = (turn * Math.PI) / 180;
  const [x, y] = turned(MAPS[map].turn, Math.sin(a), Math.cos(a));
  return (Math.atan2(x, -y) * 180) / Math.PI;
}

/** The floor a place is on, counted as in `floorName`. The first when its height says no other. */
export function floorAt(map: string, x: number, y: number, z: number): number {
  const within = ([[ax, az], [bx, bz]]: Corners): boolean => x >= Math.min(ax, bx) && x <= Math.max(ax, bx) && z >= Math.min(az, bz) && z <= Math.max(az, bz);
  const on = ([, part]: [string, string]): boolean => !!REACH[map]?.[part]?.some(([from, to, parts]) => y >= from && y < to && (!parts || parts.some(within)));
  return Math.max(0, MAPS[map]?.floors.findIndex(on) ?? 0);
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

/** An item's larger picture, or its icon where there is none. */
export async function large(id: string): Promise<string> {
  const name = `large/${id}`;
  try {
    const blob = await picture(name, "image/webp");
    if (!urls.has(name)) urls.set(name, URL.createObjectURL(blob));
    return urls.get(name)!;
  } catch {
    return icon(id);
  }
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
