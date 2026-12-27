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

const state = {
  ping: { ms: 17.4, online: true, alert: false },
  hw: { gpu_c: 34, cpu_pct: 10.2, hot: false },
  panel: { page: "clock", held: false },
  claude: { waiting: 0, working: 2, since: null },
  route: { best: "direct", enough: true, tie: false },
  mic: { muted: false },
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
  for (const kind of KINDS.filter((k) => !LAYOUTS.includes(k))) {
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
  for (const kind of ["ping", "hw", "panel"]) assert.equal(face(kind, { ...state, ping: null, hw: null, panel: null }).text, "–");
});

test("faces", () => {
  const ping = (p) => look("ping", { ping: p });
  assert.deepEqual(look("ping"), ["wifi", "Network", false, false]);
  assert.deepEqual(ping({ ms: null, online: false, alert: true }), ["wifi", "Offline", true, false]);
  assert.equal(ping({ ms: null, online: true, alert: true })[1], "Lost");
  assert.equal(ping({ ms: 90, online: true, alert: true })[1], "Spike");
  assert.deepEqual(look("hw", { hw: { hot: true } }), ["chip", "GPU hot", true, false]);
  assert.deepEqual(look("hw", { hw: { hot: true, low: true } }), ["chip", "Memory low", true, false]);
  assert.deepEqual(look("hw", { hw: { low: true, crashed: true } }), ["chip", "Crashed", true, false]);
  assert.deepEqual(look("panel", { panel: { page: "net", held: true } }), ["pin", "Held", false, false]);
  assert.equal(look("claude")[1], "2 working");
  assert.equal(look("route")[1], "Direct");
  assert.equal(look("route", { route: { best: "direct", enough: true, tie: true } })[1], "Route tie");
  assert.equal(look("route", { route: { best: "direct", enough: false, tie: false } })[1], "–");
  assert.equal(look("route", state, { check: { path: "relay", ms: 31 } })[1], "31 ms");
  assert.deepEqual(look("mic", { mic: { muted: true } }), ["micOff", "Muted", true, false]);
  assert.deepEqual(look("work", { desktop: { name: "Code", code: true } }), ["code", "Code", false, false]);
  assert.deepEqual(look("clip"), ["record", "Save clip", false, false]);
  assert.deepEqual(look("clip", { clip: { on: false } }), ["film", "Clips off", false, true]);
  assert.deepEqual(look("clip", state, { clipped: 1 }), ["check", "Saved", true, false]);
  assert.deepEqual(look("globe", { globe: { on: false } }), ["globe", "Globe off", false, true]);
});

test("match", () => {
  const m = { seconds: 929.7, kills: 5, deaths: 2, assists: 7, cs: 110 };
  assert.deepEqual(face("match", { match: m }).lines, ["15:29", "5/2/7", "7.1 cs/min"]);
  assert.equal(face("match", { match: { ...m, seconds: 5 } }).lines[2], "");
  assert.equal(face("match", state).text, "No match");
});

test("no key repeats a number the mini screen shows", () => {
  for (const kind of ["ping", "hw", "panel"]) assert.doesNotMatch(face(kind, state).text, /\d/, kind);
});

test("claude_lights_only_for_a_new_wait", () => {
  const waiting = (since) => ({ claude: { waiting: 3, working: 2, since } });
  assert.deepEqual(look("claude", waiting(20), { seen: 10 }), ["chat", "3 waiting", true, false]);
  assert.equal(face("claude", waiting(10), { seen: 10 }).alert, false, "already seen");
  assert.equal(face("claude", waiting(5), { seen: 10 }).alert, false, "the new one was answered elsewhere");
  assert.equal(face("claude", waiting(20)).alert, false, "nothing known yet");
});

test("actions", () => {
  assert.equal(action("panel", 599), "/panel/next");
  assert.equal(action("panel", 600), "/panel/auto");
  assert.equal(action("route", 600), "/open");
  assert.equal(action("clip", 600), "/clip/stop");
  assert.equal(action("mic", 5000), "/mic", "a key with no hold does its press");
  assert.equal(action("split", 0), "/arrange/split");
  assert.equal(action("other", 0), null);
});

test("only a key with a hold waits to be let go", () => {
  const { instant } = Keys;
  for (const kind of ["ping", "hw", "mic", "split"]) assert.ok(instant(kind, state), kind);
  for (const kind of ["panel", "route", "clip"]) assert.ok(!instant(kind, state), kind);
  const raid = { ...state, tarkov: { raid: {}, picked: true } };
  for (const kind of ["match", "route", "split", "main", "grid"]) assert.ok(instant(kind, raid), kind);
  for (const kind of ["work", "globe", "undo"]) assert.ok(!instant(kind, raid), kind);
});

test("the key of the page on the mini screen is marked", () => {
  const { shown } = Keys;
  const at = (page, more = {}) => ({ ...state, ...more, panel: { page, held: false, scene: "raid" } });
  const marked = (s) => KINDS.filter((k) => shown(k, s).on);
  const tarkov = { raid: { map: "Woods", since: null }, picked: false, front: true };
  assert.deepEqual(marked(at("net")), ["ping"]);
  assert.deepEqual(marked(at("crash")), ["hw"]);
  assert.deepEqual(marked(at("clock")), []);
  for (const [page, kind] of [["map", "work"], ["quests", "match"], ["items", "globe"], ["raid", "route"]]) assert.deepEqual(marked(at(page, { tarkov })), [kind]);
  assert.deepEqual(marked(null ?? {}), []);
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
  assert.deepEqual(look("undo", on({ raid: null, picked: false })), ["book", "Wiki", false, true]);
  assert.equal(look("undo", on({ raid, picked: true }))[1], "Hold: wiki");
  assert.equal(action("undo", 0, on({ raid, picked: true })), null, "it would cover the raid");
  assert.equal(action("undo", 600, on({ raid, picked: true })), "/tarkov/wiki");
  assert.equal(action("undo", 0, on({ raid: null, picked: true })), "/tarkov/wiki");
  assert.equal(action("match", 0, on({})), "/panel/quests");
  assert.equal(action("route", 600, on({ raid })), "/panel/raid");
  assert.equal(action("route", 0, on({ raid: null })), "/panel/history");
  assert.equal(action("mic", 0, on({})), "/mic");
});
