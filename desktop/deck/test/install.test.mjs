import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { findApps, install, remove } from "../install.mjs";
import { APPS, buildScene, SCENE } from "../scene.mjs";

const paths = Object.fromEntries(APPS.map((a) => [a.name, `C:/${a.name}.lnk`]));
const icons = path.join(import.meta.dirname, "../icons");

function setup(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "rig-doctor-deck-"));
  t.after(() => fs.rmSync(root, { recursive: true }));
  const o = { dockDir: path.join(root, "dock"), appDir: path.join(root, "app"), paths, running: false };
  fs.mkdirSync(path.join(o.dockDir, "profiles/MINE.sdProfile"), { recursive: true });
  fs.mkdirSync(path.join(o.dockDir, "plugins/other.sdPlugin"), { recursive: true });
  fs.writeFileSync(path.join(o.dockDir, "profiles/MINE.sdProfile/manifest.json"), '{"Name":"mine"}');
  return { root, o, list: () => fs.readdirSync(root, { recursive: true }).sort(), profiles: () => fs.readdirSync(path.join(o.dockDir, "profiles")).sort() };
}

test("scene_places_every_key", () => {
  const { Actions } = buildScene(paths);
  assert.equal(Object.keys(Actions).length, 18);
  assert.equal(Actions["0,2"].UUID, "com.rigdoctor.deck.claude");
  assert.equal(Actions["4,2"].UUID, "com.rigdoctor.deck.route");
  assert.equal(Actions["2,1"].Settings.path, "C:/Discord.lnk");
  assert.equal(Actions["4,0"].UUID, "com.rigdoctor.deck.mark");
  assert.equal(new Set(Object.values(Actions).map((a) => a.ActionID)).size, 18);
});

test("every icon and plugin action the scene names exists", () => {
  const plugin = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "../com.rigdoctor.deck.sdPlugin/manifest.json"), "utf8"));
  const known = plugin.Actions.map((a) => a.UUID);
  for (const a of Object.values(buildScene(paths).Actions)) {
    if (a.States[0].Image) assert.ok(fs.existsSync(path.join(icons, a.States[0].Image)), a.States[0].Image);
    if (a.UUID.startsWith("com.rigdoctor")) assert.ok(known.includes(a.UUID), a.UUID);
  }
});

test("refuses_while_running", (t) => {
  const { o, list } = setup(t);
  const before = list();
  assert.throws(() => install({ ...o, running: true }), /VSD Craft is open/);
  assert.throws(() => remove({ ...o, running: true }), /VSD Craft is open/);
  assert.deepEqual(list(), before);
});

test("backs_up_then_adds_one_scene", (t) => {
  const { o, profiles } = setup(t);
  install(o);
  assert.deepEqual(profiles(), ["MINE.sdProfile", SCENE].sort());
  const backup = fs.readdirSync(o.dockDir).find((d) => d.startsWith("profiles-backup-"));
  for (const dir of ["profiles", backup]) assert.equal(fs.readFileSync(path.join(o.dockDir, dir, "MINE.sdProfile/manifest.json"), "utf8"), '{"Name":"mine"}');
  const { token, port } = JSON.parse(fs.readFileSync(path.join(o.appDir, "deck.json"), "utf8"));
  assert.match(token, /^[0-9a-f]{64}$/);
  const config = fs.readFileSync(path.join(o.dockDir, "plugins/com.rigdoctor.deck.sdPlugin/config.js"), "utf8");
  assert.ok(config.includes(token) && config.includes(String(port)));
});

test("second_run_keeps_one_scene_and_token", (t) => {
  const { o, profiles } = setup(t);
  const token = () => fs.readFileSync(path.join(o.appDir, "deck.json"), "utf8");
  install(o);
  const first = token();
  const scene = path.join(o.dockDir, "profiles", SCENE, "manifest.json");
  fs.writeFileSync(scene, '{"Name":"moved around"}');
  install({ ...o, now: new Date(Date.now() + 1000) });
  assert.equal(fs.readFileSync(scene, "utf8"), '{"Name":"moved around"}');
  assert.equal(token(), first);
  assert.equal(profiles().length, 2);
});

test("dry_run_writes_nothing", (t) => {
  const { o, list } = setup(t);
  const before = list();
  assert.ok(install({ ...o, running: true, dryRun: true }).length >= 4);
  assert.deepEqual(list(), before);
});

test("remove_restores_the_folder_listing", (t) => {
  const { o, list } = setup(t);
  const before = list();
  install(o);
  remove(o);
  assert.deepEqual(list().filter((f) => !f.includes("profiles-backup-") && f !== "app"), before);
});

test("missing_app_is_left_empty_and_reported", (t) => {
  const { o } = setup(t);
  const { Discord, ...rest } = paths;
  assert.ok(install({ ...o, paths: rest }).some((l) => l.includes("Discord")));
  const scene = JSON.parse(fs.readFileSync(path.join(o.dockDir, "profiles", SCENE, "manifest.json"), "utf8"));
  assert.equal(scene.Actions["2,1"], undefined);
});

test("work apps are written once and then left to the user", (t) => {
  const { o } = setup(t);
  const file = path.join(o.appDir, "deck.json");
  install({ ...o, work: [{ run: "C:/a.exe", args: [] }] });
  const first = JSON.parse(fs.readFileSync(file, "utf8"));
  assert.equal(first.work[0].run, "C:/a.exe");
  assert.equal(first.auto_clip, true);
  fs.writeFileSync(file, JSON.stringify({ ...first, auto_clip: false }));
  install({ ...o, work: [{ run: "C:/b.exe", args: [] }], now: new Date(Date.now() + 1000) });
  const second = JSON.parse(fs.readFileSync(file, "utf8"));
  assert.equal(second.work[0].run, "C:/a.exe");
  assert.equal(second.auto_clip, false);
});

test("apps are found by their shortcut", (t) => {
  const { root } = setup(t);
  fs.writeFileSync(path.join(root, "Warp.lnk"), "");
  assert.deepEqual(Object.keys(findApps([root])), ["Warp"]);
});
