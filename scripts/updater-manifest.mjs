#!/usr/bin/env node
// Writes latest.json, the file installed copies of the desktop app read to find an update.
//   node scripts/updater-manifest.mjs <bundle dir> [download base URL]
//
// <bundle dir> is desktop/src-tauri/target/release/bundle after a signed build: it holds the NSIS
// setup and the MSI, each with a .sig beside it. The version comes from tauri.conf.json, which the
// release workflow has already set from the tag, so the manifest and the installers always agree.
//
// The manifest lists one entry per installer type. An app installed from the setup .exe updates
// with the setup .exe, and one installed from the .msi with the .msi, so an update never changes
// how or where the app is installed.
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const REPO = 'https://github.com/stitts-dev/rig-doctor';

/** The name GitHub gives an uploaded release file: spaces become dots. */
export const assetName = (file) => file.replace(/ /g, '.');

/** The first line of the release notes that says something, without Markdown heading marks. */
export function summary(notes) {
  const line = notes.split(/\r?\n/).map((l) => l.trim().replace(/^#+\s*/, '')).find((l) => l);
  return line ?? '';
}

/** The one installer in `dir` with this ending, and its signature. Anything else is an error. */
function signed(dir, ending) {
  const found = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith(ending)) : [];
  if (found.length !== 1) throw new Error(`Expected one *${ending} in ${dir}, found ${found.length}`);
  const sig = join(dir, `${found[0]}.sig`);
  if (!existsSync(sig)) throw new Error(`No signature beside ${found[0]}: was the build signed (TAURI_SIGNING_PRIVATE_KEY)?`);
  return { file: found[0], signature: readFileSync(sig, 'utf8').trim() };
}

export function manifest(bundle, version, base, notes, now = new Date()) {
  const entry = ({ file, signature }) => ({ signature, url: `${base}/${assetName(file)}` });
  const nsis = entry(signed(join(bundle, 'nsis'), '-setup.exe'));
  const msi = entry(signed(join(bundle, 'msi'), '.msi'));
  return {
    version,
    notes,
    pub_date: now.toISOString(),
    // The bare key is what a copy that can't tell how it was installed falls back to.
    platforms: { 'windows-x86_64-nsis': nsis, 'windows-x86_64-msi': msi, 'windows-x86_64': nsis },
  };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const [bundle, baseArg] = process.argv.slice(2);
  if (!bundle) {
    console.error('Usage: node scripts/updater-manifest.mjs <bundle dir> [download base URL]');
    process.exit(2);
  }
  const { version } = JSON.parse(readFileSync(join(root, 'desktop', 'src-tauri', 'tauri.conf.json'), 'utf8'));
  const notesFile = join(root, 'desktop', 'release-notes', `${version}.md`);
  const notes = existsSync(notesFile) ? summary(readFileSync(notesFile, 'utf8')) : '';
  const base = baseArg ?? `${REPO}/releases/download/desktop-v${version}`;
  const out = join(bundle, 'latest.json');
  writeFileSync(out, `${JSON.stringify(manifest(bundle, version, base, notes), null, 2)}\n`);
  console.log(`${out}: version ${version}, ${base}`);
}
