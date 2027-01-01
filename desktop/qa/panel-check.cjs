// Checks the mini screen's Home page and when it comes up, and the deck's Globe key on the wallpaper,
// against the replay backend. Run `pnpm dev`, then `node qa/panel-check.cjs [outDir]`, as home-check.cjs.
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

const URL = process.env.GLOBE_URL || 'http://127.0.0.1:1420/';
const OUT = path.resolve(process.argv[2] || 'qa-out');
fs.mkdirSync(OUT, { recursive: true });
let failed = 0;
const ok = (yes, what) => {
  if (!yes) failed++;
  console.log(`${yes ? 'ok  ' : 'FAIL'} ${what}`);
};
const HOME = { waiting: ['docs'], more: 0, since: 1, working: 1, devices: 5, unnamed: 2, looking: false };

(async () => {
  const browser = await chromium.launch({ args: ['--use-gl=swiftshader', '--enable-webgl', '--ignore-gpu-blocklist'] });
  const page = await browser.newPage({ viewport: { width: 800, height: 480 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto(`${URL}panel.html`);
  await page.waitForFunction(() => globalThis.replayPanel);
  const now = () => page.getAttribute('#stage', 'data-page');
  const set = async (patch) => {
    await page.evaluate((p) => Object.assign(globalThis.replayPanel, p), patch);
    await page.waitForTimeout(1500);
  };
  const shot = (name) => page.waitForTimeout(500).then(() => page.screenshot({ path: path.join(OUT, `panel-${name}.png`) }));
  const fits = () => page.evaluate(() => {
    const foot = document.getElementById('foot').getBoundingClientRect().top;
    return [...document.querySelectorAll('#page-home *')].every((e) => { const r = e.getBoundingClientRect(); return r.right <= 771 && r.bottom <= foot + 1 && r.top >= 90; });
  });

  await page.waitForTimeout(1500);
  ok(await now() === 'clock', 'a session already waiting at the start is not news');
  await set({ home: { ...HOME, waiting: ['fix login', 'docs'], since: 2 } });
  ok(await now() === 'home', 'one that starts to wait brings Home up');
  ok(await page.textContent('#homeNames') === 'fix logindocs' && await fits(), 'with the newest name first');
  await shot('two');
  await set({ home: { ...HOME, waiting: [], since: null } });
  ok(await now() === 'clock', 'and it goes away once answered');
  await set({ hold: 'home', home: { ...HOME, waiting: ['a session with a name far too long for one line of it', 'b', 'c', '<b>d</b>'], more: 3, since: 2 } });
  ok(await now() === 'home' && await fits(), 'a held page stays, and long names fit');
  ok(await page.locator('#homeNames li').count() === 4 && (await page.textContent('#homeNames')).endsWith('and 4 more'), 'names there is no room for are counted');
  await shot('many');
  await set({ home: { ...HOME, waiting: ['docs'] } });
  await shot('one');
  await set({ home: { ...HOME, waiting: [], since: null } });
  ok((await page.textContent('#homeNames')) === 'Nothing needs you', 'nothing waiting says so');
  await shot('none');
  await set({ gpu: { temp_c: 90, util_pct: 99, vram_used_gb: 5, vram_total_gb: 6 } });
  ok(await now() === 'sys', 'a hot GPU still comes first');
  await set({ gpu: null, hold: null, home: { ...HOME, waiting: [], since: null, looking: true } });
  ok(await now() === 'home', 'Find devices shows while it looks');
  await set({ mode: 'game', game: 'League of Legends', home: null });
  ok(await now() === 'net', 'a game gets its own pages');
  await set({ home: { ...HOME, since: 99 } });
  ok(await now() !== 'home', 'and no news over them');
  await page.evaluate(() => localStorage.setItem('wallpaper.prefs.2', JSON.stringify({ agents: false })));
  await set({ mode: 'idle', hold: 'home', home: { ...HOME, waiting: ['private'], since: 100 } });
  ok(!(await page.textContent('#homeNames')).includes('private'), "agents turned off in the menu don't show here either");
  ok(!errors.length, `no errors ${errors.join('; ')}`);
  await page.close();

  // The Globe key, as the backend passes it on.
  const wall = await browser.newPage({ viewport: { width: 1480, height: 920 } });
  await wall.route('**/src/backend.ts*', async (route) => {
    const r = await route.fetch();
    route.fulfill({ response: r, body: (await r.text()).replace('const emit = (event, payload)', 'const emit = globalThis.replayEmit = (event, payload)') });
  });
  await wall.goto(`${URL}wallpaper.html`);
  await wall.waitForTimeout(4000);
  const view = (home) => wall.evaluate((h) => { globalThis.replayEmit('wallpaper-view', h); return document.body.classList.contains('in'); }, home);
  ok(await view(true) === true && await view(true) === true, 'the Globe key opens Home');
  ok(await view(false) === false, 'and goes back to World');
  await browser.close();
  console.log(failed ? `${failed} failed` : 'all ok');
  process.exit(failed ? 1 : 0);
})();
