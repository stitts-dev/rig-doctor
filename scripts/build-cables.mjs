// Builds desktop/public/cables.json, the undersea cables the wallpaper can draw.
//
// Source: OpenStreetMap, ways tagged seamark:type=cable_submarine, (c) OpenStreetMap contributors,
// Open Database Licence (https://www.openstreetmap.org/copyright). The map is what volunteers have
// charted: many long cables, not all of them.
//
//   node scripts/build-cables.mjs            fetches from the Overpass API
//   node scripts/build-cables.mjs raw.json   uses a saved Overpass answer
//
// Kept: cables over 200 km that are not marked as power cables, thinned to about 5 km detail.
import { readFileSync, writeFileSync } from "node:fs";

const QUERY = '[out:json][timeout:240][maxsize:1073741824];way["seamark:type"="cable_submarine"];out geom qt;';
const MIN_KM = 200;
const DETAIL_DEG = 0.05;

const saved = process.argv[2];
const raw = saved
  ? JSON.parse(readFileSync(saved, "utf8"))
  : await (await fetch("https://overpass-api.de/api/interpreter", { method: "POST", headers: { "User-Agent": "globe-build-script/1.0" }, body: new URLSearchParams({ data: QUERY }) })).json();

const rad = Math.PI / 180;
const km = (a, b) => {
  const h = Math.sin(((b[1] - a[1]) * rad) / 2) ** 2 + Math.cos(a[1] * rad) * Math.cos(b[1] * rad) * Math.sin(((b[0] - a[0]) * rad) / 2) ** 2;
  return 2 * 6371 * Math.asin(Math.sqrt(h));
};
// Douglas-Peucker in degrees. A line that crosses the date line is left as it is.
const thin = (pts) => {
  if (pts.length < 3 || pts.some((p, i) => i && Math.abs(p[0] - pts[i - 1][0]) > 180)) return pts;
  const [a, b] = [pts[0], pts[pts.length - 1]];
  const len = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1e-9;
  let far = 0;
  let at = 0;
  for (let i = 1; i < pts.length - 1; i++) {
    const d = Math.abs((b[0] - a[0]) * (a[1] - pts[i][1]) - (a[0] - pts[i][0]) * (b[1] - a[1])) / len;
    if (d > far) [far, at] = [d, i];
  }
  return far <= DETAIL_DEG ? [a, b] : [...thin(pts.slice(0, at + 1)).slice(0, -1), ...thin(pts.slice(at))];
};

const cables = [];
for (const w of raw.elements) {
  if (!w.geometry || w.tags?.["seamark:cable_submarine:category"] === "power") continue;
  const pts = w.geometry.map((p) => [p.lon, p.lat]);
  const length = pts.reduce((s, p, i) => (i ? s + km(pts[i - 1], p) : 0), 0);
  if (length < MIN_KM) continue;
  cables.push(thin(pts).map(([x, y]) => [+x.toFixed(2), +y.toFixed(2)]));
}
const out = { source: "OpenStreetMap contributors, ODbL", fetched: raw.osm3s?.timestamp_osm_base ?? null, cables };
writeFileSync(new URL("../desktop/public/cables.json", import.meta.url), JSON.stringify(out));
console.log(`${cables.length} cables, ${cables.reduce((s, c) => s + c.length, 0)} points`);
