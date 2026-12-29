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
  assert.deepEqual(look("globe"), ["globe", "World", false, false]);
  assert.deepEqual(look("globe", { globe: { on: true, home: true } }), ["house", "Home", false, false]);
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
  assert.equal(action("claude", 0), "/claude");
  assert.equal(action("claude", 600), "/panel/home");
  assert.equal(action("globe", 0), "/globe");
  assert.equal(action("globe", 600), "/globe/off");
  assert.equal(action("mic", 5000), "/mic", "a key with no hold does its press");
  assert.equal(action("split", 0), "/arrange/split");
  assert.equal(action("other", 0), null);
});
