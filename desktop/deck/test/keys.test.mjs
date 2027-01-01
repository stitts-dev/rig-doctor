import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

// Plain scripts in the plugin's page, so they are run as such here.
for (const file of ["icons.js", "keys.js"]) vm.runInThisContext(fs.readFileSync(new URL(`../com.rigdoctor.deck.sdPlugin/${file}`, import.meta.url), "utf8"));
const { Icons } = globalThis;
const { face, action } = globalThis.Keys;
const KINDS = JSON.parse(fs.readFileSync(new URL("../com.rigdoctor.deck.sdPlugin/manifest.json", import.meta.url), "utf8")).Actions.map((a) => a.UUID.split(".").pop());
const LAYOUTS = ["split", "main", "grid", "undo"];
/** Keys that do a thing and never say anything else. */
const PLAIN = [...LAYOUTS, "back", "snip"];

const state = {
  hw: { gpu_c: 34, cpu_pct: 10.2, hot: false },
  panel: { page: "clock", held: false },
  route: { best: "direct", enough: true, tie: false },
  overlay: { on: false },
  desktop: { name: "Games", code: false },
  clip: { on: true },
  match: null,
  globe: { on: true },
};
const look = (kind, s = state, local) => {
  const f = face(kind, s, local);
  return [f.icon, f.text, f.alert, f.off];
};

test("failed_poll_shows_dashes", () => {
  for (const kind of KINDS.filter((k) => !PLAIN.includes(k))) {
    const f = face(kind, null);
    assert.deepEqual([f.text, f.alert, f.off], ["–", false, true], kind);
  }
});

test("every key has an icon, and a press that does something", () => {
  for (const kind of KINDS) {
    assert.ok(Icons[face(kind, state).icon], kind);
    assert.ok(Icons[face(kind, null).icon], kind);
    assert.ok(action(kind, 0), kind);
  }
});

test("a stale reading is a dash too", () => {
  for (const kind of ["power", "hw", "panel"]) assert.equal(face(kind, { ...state, hw: null, panel: null }).text, "–");
});

test("faces", () => {
  assert.deepEqual(look("hw", { hw: { hot: true } }), ["chip", "GPU hot", true, false]);
  assert.deepEqual(look("hw", { hw: { hot: true, low: true } }), ["chip", "Memory low", true, false]);
  assert.deepEqual(look("hw", { hw: { low: true, crashed: true } }), ["chip", "Crashed", true, false]);
  assert.deepEqual(look("panel", { panel: { page: "net", held: true } }), ["cycle", "Next page", false, false]);
  assert.deepEqual(look("power"), ["bolt", "Power", false, false]);
  const visual = (v, page = "map") => look("power", { panel: { page }, visual: v });
  assert.deepEqual(visual({ busy: true, ready: false }), ["chart", "Drawing", false, false]);
  assert.deepEqual(visual({ busy: false, ready: true }), ["chart", "New chart", true, false]);
  assert.equal(visual({ busy: false, ready: true }, "visual")[1], "Power", "already on screen");
  assert.equal(look("route")[1], "Direct");
  assert.equal(look("route", { route: { best: "direct", enough: true, tie: true } })[1], "Route tie");
  assert.equal(look("route", { route: { best: "direct", enough: false, tie: false } })[1], "–");
  assert.equal(look("route", state, { check: { path: "relay", ms: 31 } })[1], "31 ms");
  assert.deepEqual(look("overlay"), ["gauge", "Show stats", false, true]);
  assert.deepEqual(look("overlay", { overlay: { on: true } }), ["gauge", "Hide stats", false, false]);
  assert.deepEqual(look("work", { desktop: { name: "Code", code: true } }), ["desktops", "Leave code", false, false]);
  assert.deepEqual(look("work"), ["code", "Code", false, false]);
  assert.deepEqual(look("clip"), ["record", "Save clip", false, false]);
  assert.deepEqual(look("clip", { clip: { on: false } }), ["film", "Start clips", false, true]);
  assert.deepEqual(look("clip", state, { clipped: 1 }), ["check", "Saved", true, false]);
  assert.deepEqual(look("globe", { globe: { on: false } }), ["globe", "Show globe", false, true]);
  assert.equal(look("globe")[1], "Hide globe");
});

test("match", () => {
  const m = { seconds: 929.7, kills: 5, deaths: 2, assists: 7, cs: 110 };
  assert.deepEqual(face("match", { match: m }).lines, ["15:29", "5/2/7", "7.1 cs/min"]);
  assert.equal(face("match", { match: { ...m, seconds: 5 } }).lines[2], "");
  assert.equal(face("match", state).text, "No match");
});

test("no key repeats a number the mini screen shows", () => {
  for (const kind of ["power", "hw", "panel"]) assert.doesNotMatch(face(kind, state).text, /\d/, kind);
});

test("actions", () => {
  assert.equal(action("panel", 599), "/panel/next");
  assert.equal(action("panel", 600), "/panel/auto");
  assert.equal(action("power", 0), "/panel/power");
  assert.equal(action("power", 600), "/visual");
  assert.equal(action("route", 600), "/open");
  assert.equal(action("clip", 600), "/clip/stop");
  assert.equal(action("overlay", 5000), "/overlay", "a key with no hold does its press");
  assert.equal(action("split", 0), "/arrange/split");
  assert.equal(action("snip", 0), "/snip");
  assert.equal(action("other", 0), null);
});

test("only a key with a hold waits to be let go", () => {
  const { instant } = Keys;
  for (const kind of ["hw", "back", "overlay", "split"]) assert.ok(instant(kind, state), kind);
  for (const kind of ["power", "panel", "route", "clip"]) assert.ok(!instant(kind, state), kind);
  const raid = { ...state, tarkov: { raid: {}, picked: true } };
  for (const kind of ["match", "route", "main", "grid", "split"]) assert.ok(instant(kind, raid), kind);
  for (const kind of ["work", "globe", "undo"]) assert.ok(!instant(kind, raid), kind);
});

test("the key of the page on the mini screen is marked", () => {
  const { shown } = Keys;
  const at = (page, more = {}) => ({ ...state, ...more, panel: { page, held: false, scene: "raid" } });
  const marked = (s) => KINDS.filter((k) => shown(k, s).on);
  const tarkov = { raid: { map: "Woods", since: null }, picked: false, front: true };
  assert.deepEqual(marked(at("power")), ["power"]);
  assert.deepEqual(marked(at("crash")), ["hw"]);
  assert.deepEqual(marked(at("clock")), []);
  for (const [page, kind] of [["map", "work"], ["quests", "match"], ["items", "globe"], ["raid", "route"]]) assert.deepEqual(marked(at(page, { tarkov })), [kind]);
  assert.deepEqual(marked(null ?? {}), []);
});

test("between raids Kits and Gunsmith have keys of their own, off the map", () => {
  const { shown } = Keys;
  const at = (page, tarkov) => ({ ...state, panel: { page, held: true, scene: "lobby" }, tarkov: { raid: null, front: true, builds: true, kits: true, ...tarkov } });
  for (const page of ["quests", "items", "kits", "gunsmith", "power"]) {
    assert.deepEqual(["split", "undo"].map((k) => face(k, at(page)).text), ["Kits", "Gunsmith"], page);
    assert.deepEqual(["split", "undo"].map((k) => action(k, 0, at(page))), ["/panel/kits", "/panel/gunsmith"], page);
  }
  assert.equal(action("undo", 600, at("gunsmith")), "/tarkov/wiki");
  assert.deepEqual(["split", "undo"].map((k) => face(k, at("quests", { kits: false, builds: false })).off), [true, true], "grey with nothing to show");
  assert.equal(shown("split", at("kits")).on, true);
  assert.equal(shown("globe", at("kits")).on, false);
  assert.equal(shown("undo", at("gunsmith")).on, true);
  assert.deepEqual(["globe", "match"].map((k) => face(k, at(k === "globe" ? "items" : "quests")).text), ["Items", "No raid"], "one key for each");
  for (const s of [at("map"), at("quests", { raid: { map: "Woods", since: null } })]) assert.deepEqual(["split", "undo"].map((k) => action(k, 0, s)), ["/tarkov/zoom", "/tarkov/layer"], "the map's keys");
});

test("where they have none, a second press goes on to the kits or the guns to build", () => {
  const { shown } = Keys;
  const at = (page, tarkov) => ({ ...state, panel: { page, held: true, scene: "raid" }, tarkov: { raid: { map: "Woods", since: null }, front: true, builds: false, kits: true, ...tarkov } });
  assert.equal(action("globe", 0, at("items")), "/panel/kits");
  assert.equal(face("globe", at("items")).text, "Kits");
  assert.equal(action("globe", 600, at("items")), "/tarkov/items/clear", "a hold still clears the list");
  assert.equal(action("globe", 0, at("items", { kits: false })), "/panel/items", "no kits to show");
  assert.equal(action("globe", 0, at("kits")), "/panel/items");
  assert.equal(face("globe", at("items", { news: "sold" })).text, "Sold", "news comes first");
  assert.equal(shown("globe", at("kits")).on, true);
  const away = (page, tarkov) => at(page, { raid: null, front: false, builds: true, ...tarkov });
  assert.equal(action("match", 0, away("quests")), "/panel/gunsmith");
  assert.equal(face("match", away("quests")).text, "Gunsmith");
  assert.equal(action("match", 0, away("gunsmith")), "/panel/quests");
  assert.equal(action("match", 0, away("quests", { builds: false })), "/panel/quests", "nothing to build");
  assert.equal(action("match", 0, at("quests")), "/panel/quests", "not in a raid");
  assert.equal(face("match", away("quests", { found: true })).text, "Match found");
  assert.equal(shown("match", away("gunsmith")).on, true);
  assert.equal(shown("match", { ...away("gunsmith"), tarkov: null }).on, false, "with the game closed the key is League's");
});

test("tabbed out of Tarkov the window keys do their own jobs, and the raid stays", () => {
  const away = { ...state, panel: { page: "clock", held: false, scene: "away" }, tarkov: { raid: { map: "Woods", since: null }, front: false } };
  assert.equal(face("split", away).text, "Split");
  assert.equal(action("grid", 0, away), "/arrange/grid");
  assert.equal(action("undo", 0, away), "/arrange/undo");
  assert.equal(face("match", away).lines[0], "Woods");
  const league = { ...away, panel: { scene: "game" }, match: { seconds: 60, kills: 1, deaths: 0, assists: 0, cs: 5 } };
  assert.equal(face("match", league).lines[0], "1:00", "another game in front has its own match");
});

test("the coach's keys, while League is in front", () => {
  const { shown, instant } = Keys;
  const match = { seconds: 735, kills: 4, deaths: 3, assists: 1, cs: 86 };
  const on = (coach, page = "net") => ({ ...state, match, coach: { front: true, on: true, any: true, fresh: false, ...coach }, panel: { page, held: false, scene: "game" } });
  const four = (s) => ["work", "main", "grid", "globe"].map((k) => face(k, s).text);
  assert.deepEqual(four(on()), ["View", "Previous", "Next", "Stop coach"]);
  assert.deepEqual(look("globe", on({ on: false, any: false })), ["coach", "Start coach", false, true]);
  assert.ok(face("work", on({ any: false })).off, "nothing to show yet");
  assert.deepEqual(["work", "main", "grid", "globe", "split", "undo"].map((k) => action(k, 0, on())), ["/coach/view", "/coach/previous", "/coach/next", "/coach/toggle", "/chat/new", "/panel/chat"]);
  assert.deepEqual(face("match", on({ fresh: true })), { lines: ["12:15", "4/3/1", "7.0 cs/min"], alert: true });
  assert.equal(face("match", on()).alert, false);
  assert.deepEqual([0, 600].map((ms) => action("match", ms, on())), ["/panel/call", "/open"]);
  assert.equal(action("match", 0, on({ any: false })), "/open");
  assert.ok(!instant("match", on()) && instant("work", on()));
  const marked = (page) => KINDS.filter((k) => shown(k, on({}, page)).on);
  const chat = (c, page) => ({ ...on({}, page), chat: c });
  assert.deepEqual(look("split", chat({ busy: true, any: true })), ["camera", "Thinking", false, false]);
  assert.deepEqual(look("split", on()), ["camera", "New chat", false, false]);
  assert.deepEqual(look("undo", on()), ["chat", "Last chat", false, true]);
  assert.deepEqual(look("undo", chat({ any: true, ready: true })), ["chat", "Answer", true, false]);
  assert.deepEqual(look("undo", chat({ any: true, ready: true }, "chat")), ["chat", "Last chat", false, false]);
  assert.equal(action("undo", 600, on()), "/chat/open");
  assert.deepEqual(marked("chat"), ["undo"]);
  assert.deepEqual([marked("call"), marked("plan"), marked("matchup")], [["match"], ["work"], ["work"]]);
  const away = on({ front: false });
  assert.notDeepEqual(four(away), four(on()));
  assert.equal(action("grid", 0, away), "/arrange/grid");
  assert.equal(action("match", 0, away), "/open");
});

test("with nobody there the keys go grey, but not news", () => {
  const { shown } = Keys;
  const afk = { ...state, panel: { page: "clock", held: false, scene: "afk" } };
  for (const kind of KINDS) assert.ok(shown(kind, afk).off, kind);
  assert.ok(!shown("hw", { ...afk, hw: { crashed: true } }).off);
});

test("tarkov", () => {
  const ago = (min) => new Date(Date.now() - min * 60_000 - 500).toISOString();
  const raid = { map: "Lighthouse", minutes: 40, server: "Toronto", scav: false, since: ago(12) };
  const last = { map: "Lighthouse", server: "Toronto", ping: 45.6 };
  const on = (tarkov) => ({ ...state, tarkov });
  const lines = (r) => face("match", on({ raid: { ...raid, ...r } })).lines;
  assert.deepEqual(lines({}), ["Lighthouse", "27:59", "left"]);
  assert.deepEqual(lines({ scav: true }), ["Lighthouse", "12:00", "in raid"]);
  assert.deepEqual(lines({ minutes: null }), ["Lighthouse", "12:00", "in raid"]);
  assert.deepEqual(face("match", on({ raid: { ...raid, since: null } })), { lines: ["Lighthouse", "Loading", "Match found"], alert: true });
  assert.deepEqual(look("match", on({ raid: null, found: true })), ["trophy", "Match found", true, false]);
  assert.deepEqual(look("globe", on({ raid, news: "sold" })), ["box", "Sold", true, false]);
  assert.deepEqual(look("globe", on({ raid, news: "insurance" })), ["box", "Insurance", true, false]);
  assert.deepEqual(look("globe", on({ raid, news: null })), ["box", "Items", false, false]);
  assert.equal(action("globe", 0, on({ raid })), "/panel/items");
  assert.equal(action("globe", 600, on({ raid })), "/tarkov/items/clear");
  assert.equal(lines({ since: ago(50) })[1], "0:00");
  assert.deepEqual(look("route", on({ raid, last })), ["route", "Toronto", false, false]);
  assert.equal(look("route", on({ raid: { ...raid, server: null } }))[1], "This PC");
  assert.equal(look("route", on({ raid: null, last }))[1], "46 ms");
  for (const kind of ["match", "route"]) assert.deepEqual(look(kind, on({ raid: null, last: null })).slice(1), ["No raid", false, true]);
  for (const kind of [...LAYOUTS, "work", "globe"]) {
    const f = face(kind, on({ raid }));
    assert.ok(Icons[f.icon], kind);
    assert.notDeepEqual(f, face(kind, state), kind);
    assert.doesNotMatch(String(action(kind, 0, on({ raid }))), /arrange|work|globe/, "nothing that leaves the game");
  }
  assert.equal(action("work", 0, on({})), "/tarkov/map");
  assert.equal(action("work", 600, on({})), "/tarkov/map/other");
  assert.equal(action("grid", 900, on({})), "/tarkov/next", "no hold of its own");
  assert.equal(action("split", 0, on({ raid })), "/tarkov/zoom");
  assert.equal(action("split", 600, on({ raid })), "/tarkov/zoom");
  // On the map: what a press switches to. From another page: what it brings up.
  const at = (page, tarkov) => ({ ...on({ raid, ...tarkov }), panel: { page, held: true, scene: "raid" } });
  assert.deepEqual(look("undo", at("map", { quests: false })), ["book", "Quests", false, false]);
  assert.deepEqual(look("undo", at("map", { quests: true })), ["exit", "Extracts", false, false]);
  assert.equal(look("undo", at("items", { quests: false }))[1], "Extracts");
  assert.equal(look("undo", at("items", { quests: true }))[1], "Quests");
  assert.equal(look("work", at("items", { map: "Customs" }))[1], "Map");
  assert.deepEqual(look("work", at("map", { map: "Customs" })), ["floors", "Next floor", false, false]);
  assert.equal(look("work", at("map", { map: "Woods" }))[1], "Map", "it has one floor");
  assert.equal(action("undo", 0, on({ raid, picked: true })), "/tarkov/layer");
  assert.equal(action("undo", 600, on({ raid, picked: true })), "/tarkov/wiki");
  assert.equal(action("match", 0, on({})), "/panel/quests");
  assert.equal(action("route", 600, on({ raid })), "/panel/raid");
  assert.equal(action("route", 0, on({ raid: null })), "/panel/history");
  assert.equal(action("overlay", 0, on({})), "/overlay");
});
