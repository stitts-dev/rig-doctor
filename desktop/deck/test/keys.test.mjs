import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

// A plain script in the plugin's page, so it is run as one here.
vm.runInThisContext(fs.readFileSync(new URL("../com.rigdoctor.deck.sdPlugin/keys.js", import.meta.url), "utf8"));
const { face, action } = globalThis.Keys;

const state = {
  ping: { ms: 17.4, online: true, alert: false },
  hw: { gpu_c: 34, cpu_pct: 10.2, hot: false },
  panel: { page: "clock", held: false },
  claude: { waiting: 0, working: 2 },
  route: { best: "direct", enough: true, tie: false },
};

test("failed_poll_shows_dashes", () => {
  for (const kind of ["claude", "ping", "hw", "panel", "route"]) {
    const f = face(kind, null);
    assert.equal(f.value, "–", kind);
    assert.equal(f.invert, false, kind);
  }
  assert.equal(face("mark", null).value, "Mark");
});

test("a stale reading is a dash too", () => {
  for (const kind of ["ping", "hw", "panel"]) assert.equal(face(kind, { ...state, ping: null, hw: null, panel: null }).value, "–");
});

test("faces", () => {
  assert.equal(face("ping", state).value, "Network");
  assert.deepEqual(face("ping", { ping: { ms: null, online: false, alert: true } }), { label: "Network", value: "Off", sub: "", invert: true });
  assert.equal(face("ping", { ping: { ms: null, online: true, alert: true } }).value, "Lost");
  assert.equal(face("ping", { ping: { ms: 90, online: true, alert: true } }).value, "Spike");
  assert.equal(face("hw", state).value, "Hardware");
  assert.deepEqual(face("hw", { hw: { gpu_c: 88, cpu_pct: 5, hot: true } }), { label: "GPU", value: "Hot", sub: "", invert: true });
  assert.equal(face("panel", state).value, "Auto");
  assert.equal(face("claude", state).sub, "working");
  assert.equal(face("panel", { panel: { page: "net", held: true } }).value, "Held");
  assert.equal(face("route", state).value, "Direct");
  assert.equal(face("route", { route: { best: "direct", enough: true, tie: true } }).value, "Tie");
  assert.equal(face("route", { route: { best: "direct", enough: false, tie: false } }).sub, "needs matches");
  assert.equal(face("route", state, { check: { path: "relay", ms: 31 } }).sub, "ms relay");
  const at = new Date(2026, 11, 25, 17, 34).getTime();
  assert.deepEqual(face("mark", state, { marked: { at, clip: true } }), { label: "Marked", value: "5:34", sub: "with clip", invert: true });
  assert.equal(face("mark", state, { marked: { at, clip: false } }).sub, "saved");
});

test("mic and desktop", () => {
  assert.deepEqual(face("mic", { mic: { muted: true } }), { label: "Mic", value: "Muted", sub: "", invert: true });
  assert.equal(face("mic", { mic: { muted: false } }).value, "On");
  assert.equal(face("mic", { mic: null }).value, "–");
  assert.deepEqual(face("work", { desktop: { name: "Games", code: false } }), { label: "Desktop", value: "Games", sub: "tap for Code", invert: false });
  assert.equal(face("work", { desktop: { name: "Code", code: true } }).sub, "tap to leave");
});

test("clip, match and globe", () => {
  assert.equal(face("clip", { clip: { on: false } }).sub, "tap to start");
  assert.equal(face("clip", { clip: { on: true } }).value, "Save");
  assert.equal(face("clip", { clip: { on: true } }, { clipped: 1 }).value, "Saved");
  const m = { seconds: 929.7, kills: 5, deaths: 2, assists: 7, cs: 110 };
  assert.deepEqual(face("match", { match: m }), { label: "15:29", value: "5/2/7", sub: "7.1 cs/min", invert: false });
  assert.equal(face("match", { match: { ...m, seconds: 5 } }).sub, "");
  assert.equal(face("match", { match: null }).sub, "no game");
  assert.equal(face("globe", { globe: { on: true } }).value, "On");
  for (const kind of ["clip", "match", "globe"]) assert.equal(face(kind, null).value, "–");
});

test("no key repeats a number the mini screen shows", () => {
  for (const kind of ["ping", "hw", "panel"]) {
    const { label, value, sub } = face(kind, state);
    assert.doesNotMatch(label + value + sub, /\d/, kind);
  }
});

test("claude_lights_only_for_a_new_wait", () => {
  const waiting = (since) => ({ claude: { waiting: 3, working: 2, since } });
  assert.deepEqual(face("claude", waiting(20), { seen: 10 }), { label: "Claude", value: "3", sub: "waiting", invert: true });
  assert.equal(face("claude", waiting(10), { seen: 10 }).invert, false, "already seen");
  assert.equal(face("claude", waiting(5), { seen: 10 }).invert, false, "the new one was answered elsewhere");
  assert.equal(face("claude", waiting(20)).invert, false, "nothing known yet");
});

test("actions", () => {
  assert.equal(action("claude", 0), "/claude");
  assert.equal(action("ping", 0), "/panel/net");
  assert.equal(action("hw", 0), "/panel/sys");
  assert.equal(action("panel", 599), "/panel/next");
  assert.equal(action("panel", 600), "/panel/auto");
  assert.equal(action("route", 0), "/check");
  assert.equal(action("route", 600), "/open");
  assert.equal(action("mark", 0), "/mark");
  assert.equal(action("mark", 600), "/marks");
  assert.equal(action("mic", 0), "/mic");
  assert.equal(action("work", 0), "/work");
  assert.equal(action("clip", 0), "/clip");
  assert.equal(action("clip", 600), "/clip/stop");
  assert.equal(action("match", 0), "/open");
  assert.equal(action("globe", 0), "/globe");
  assert.equal(action("other", 0), null);
});
