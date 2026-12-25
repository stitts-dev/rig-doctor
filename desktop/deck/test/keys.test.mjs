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
  assert.deepEqual(face("ping", state), { label: "Ping", value: "17", sub: "ms", invert: false });
  assert.deepEqual(face("ping", { ping: { ms: null, online: false, alert: true } }), { label: "Ping", value: "OFF", sub: "no internet", invert: true });
  assert.equal(face("ping", { ping: { ms: null, online: true, alert: true } }).sub, "lost");
  assert.deepEqual(face("hw", state), { label: "GPU", value: "34°", sub: "CPU 10%", invert: false });
  assert.equal(face("hw", { hw: { gpu_c: null, cpu_pct: 5, hot: false } }).value, "–");
  assert.deepEqual(face("claude", { claude: { waiting: 1, working: 2 } }), { label: "Claude", value: "1", sub: "waiting", invert: true });
  assert.equal(face("claude", state).sub, "working");
  assert.equal(face("panel", { panel: { page: "net", held: true } }).sub, "Held");
  assert.equal(face("route", state).value, "Direct");
  assert.equal(face("route", { route: { best: "direct", enough: true, tie: true } }).value, "Tie");
  assert.equal(face("route", { route: { best: "direct", enough: false, tie: false } }).sub, "needs matches");
  assert.equal(face("route", state, { check: { path: "relay", ms: 31 } }).sub, "ms relay");
  assert.equal(face("mark", state, { marked: new Date(2026, 11, 25, 17, 34).getTime() }).value, "5:34");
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
  assert.equal(action("other", 0), null);
});
