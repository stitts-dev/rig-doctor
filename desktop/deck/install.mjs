// Puts the Rig Doctor keys on a VSD Inside M18: the plugin, one new scene, and the token both sides
// use. Existing scenes are backed up and never edited.
//
//   node desktop/deck/install.mjs --dry-run   say what would be written
//   node desktop/deck/install.mjs             install, or update the plugin (a scene already there is kept)
//   node desktop/deck/install.mjs --remove    take it all out again
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { APPS, buildScene, SCENE } from "./scene.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PLUGIN = "com.rigdoctor.deck.sdPlugin";
const PORT = 47616;

const places = ({ dockDir, appDir }) => ({
  plugin: path.join(dockDir, "plugins", PLUGIN),
  profiles: path.join(dockDir, "profiles"),
  scene: path.join(dockDir, "profiles", SCENE),
  settings: path.join(appDir, "deck.json"),
});

function check({ dockDir, running }) {
  if (running) throw new Error("VSD Craft is open. Quit it from its tray icon first, then run this again.");
  if (!fs.existsSync(path.join(dockDir, "profiles"))) throw new Error(`No VSD Craft scenes in ${dockDir}. Open VSD Craft once, then quit it.`);
}

/** The settings already in use, so running this again doesn't change the token or your choices. */
function settings(file, work) {
  try {
    const s = JSON.parse(fs.readFileSync(file, "utf8"));
    if (s.port && s.token?.length >= 32) return { ...s, work: s.work ?? work, auto_clip: s.auto_clip ?? true };
  } catch {}
  return { port: PORT, token: randomBytes(32).toString("hex"), work, auto_clip: true };
}

export function install({ dockDir, appDir, paths, work = [], running, dryRun, now = new Date() }) {
  const at = places({ dockDir, appDir });
  const backup = path.join(dockDir, `profiles-backup-${now.toISOString().replace(/[:.]/g, "-")}`);
  const missing = APPS.filter((a) => !paths[a.name]).map((a) => a.name);
  const lines = [
    `Back up scenes to  ${backup}`,
    `Add the plugin     ${at.plugin}`,
    fs.existsSync(at.scene) ? `Keep your scene    ${at.scene}` : `Add one scene      ${at.scene}`,
    `Port and token     ${at.settings}`,
    ...missing.map((name) => `Not found, so its key stays empty: ${name}`),
  ];
  if (dryRun) return lines;
  check({ dockDir, running });

  const set = settings(at.settings, work);
  const scene = JSON.stringify(buildScene(paths), null, 4);
  fs.cpSync(at.profiles, backup, { recursive: true });

  fs.rmSync(at.plugin, { recursive: true, force: true });
  fs.cpSync(path.join(HERE, PLUGIN), at.plugin, { recursive: true });
  fs.writeFileSync(path.join(at.plugin, "config.js"), `window.RIG_DOCTOR = ${JSON.stringify({ port: set.port, token: set.token })};\n`);

  // Its keys may have been moved around in VSD Craft since, so a scene already there is left alone.
  // Only our own icons in it are brought up to date.
  fs.cpSync(path.join(HERE, "icons"), path.join(at.scene, "Images"), { recursive: true });
  if (!fs.existsSync(path.join(at.scene, "manifest.json"))) fs.writeFileSync(path.join(at.scene, "manifest.json"), scene);

  fs.mkdirSync(appDir, { recursive: true });
  fs.writeFileSync(at.settings, JSON.stringify(set));
  return [...lines, "Restart Rig Doctor, then open VSD Craft and pick the Rig Doctor scene."];
}

export function remove({ dockDir, appDir, running }) {
  check({ dockDir, running });
  const { plugin, scene, settings: file } = places({ dockDir, appDir });
  for (const p of [plugin, scene, file]) fs.rmSync(p, { recursive: true, force: true });
  return [`Removed ${plugin}`, `Removed ${scene}`, `Removed ${file}`, "Backups of your scenes were left in place."];
}

/** The Start menu shortcut for each app that has one. */
export function findApps(menus) {
  const found = {};
  for (const { name, links } of APPS) {
    const file = links.flatMap((l) => menus.map((m) => path.join(m, l))).find((f) => fs.existsSync(f));
    if (file) found[name] = file.replaceAll("\\", "/");
  }
  return found;
}

/** What the coding desktop opens: the editor on this project, and the terminal, where installed. */
export function findWork(programs, project) {
  const at = (p) => path.join(programs, p).replaceAll("\\", "/");
  return [{ run: at("cursor/Cursor.exe"), args: [project] }, { run: at("Warp/warp.exe"), args: [] }].filter((p) => fs.existsSync(p.run));
}

function main(args) {
  const roaming = process.env.APPDATA;
  const menu = "Microsoft/Windows/Start Menu/Programs";
  const where = {
    dockDir: path.join(roaming, "HotSpot", "StreamDock"),
    appDir: path.join(roaming, JSON.parse(fs.readFileSync(path.join(HERE, "../src-tauri/tauri.conf.json"), "utf8")).identifier),
    running: execFileSync("tasklist", ["/FI", "IMAGENAME eq VSD Craft.exe", "/NH"], { encoding: "utf8" }).includes("VSD Craft.exe"),
  };
  const lines = args.includes("--remove")
    ? remove(where)
    : install({ ...where, paths: findApps([path.join(process.env.ProgramData, menu), path.join(roaming, menu)]), work: findWork(path.join(process.env.LOCALAPPDATA, "Programs"), path.join(HERE, "../..")), dryRun: args.includes("--dry-run") });
  console.log(lines.join("\n"));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(e.message);
    process.exitCode = 1;
  }
}
