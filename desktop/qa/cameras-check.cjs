// Checks the home view's Cameras card, in the wallpaper's page and the app's, against the replay
// backend's sample cameras. Needs Playwright and an installed Google Chrome: Playwright's own
// Chromium can't decode H.264. Run `pnpm dev`, then `node qa/cameras-check.cjs [outDir]`. Exit code
// 1 if anything fails. Screenshots go to outDir.
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

const URL_ = process.env.GLOBE_URL || 'http://127.0.0.1:1420/';
const OUT = path.resolve(process.argv[2] || 'qa-out');
fs.mkdirSync(OUT, { recursive: true });
let failed = 0;
let count = 0;
const ok = (yes, what, more = '') => {
  count++;
  if (!yes) failed++;
  console.log(`${yes ? 'ok  ' : 'FAIL'} ${what}${yes || !more ? '' : `: ${more}`}`);
};
const SIGNED_OUT = "Blink cameras, through Blink's own cloud. Unofficial: it can stop working, and Blink may restrict an account for it.";

/** Counts the picture addresses made and not yet revoked, and keeps every CSP violation. */
const watchPage = (mode) => {
  if (mode) localStorage.setItem('mock.cameras', mode);
  window.__pictures = new Set();
  window.__csp = [];
  const make = URL.createObjectURL.bind(URL);
  const revoke = URL.revokeObjectURL.bind(URL);
  URL.createObjectURL = (x) => { const u = make(x); if (x.type === 'image/jpeg') window.__pictures.add(u); return u; };
  URL.revokeObjectURL = (u) => { window.__pictures.delete(u); revoke(u); };
  document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(`${e.violatedDirective} ${e.blockedURI}`));
};

const pages = [];
async function open(browser, file, { w = 1480, h = 920, zoom = 1, mode = '', clock = false } = {}) {
  const page = await browser.newPage({ viewport: { width: Math.round(w / zoom), height: Math.round(h / zoom) }, deviceScaleFactor: zoom });
  page.errors = [];
  page.asked = [];
  page.on('pageerror', (e) => page.errors.push(String(e)));
  page.on('console', (m) => m.type() === 'error' && !m.location().url.endsWith('/favicon.ico') && page.errors.push(`${m.text()} ${m.location().url}`));
  page.on('request', (r) => page.asked.push(r.url()));
  await page.addInitScript(watchPage, mode);
  if (clock) await page.clock.install();
  await page.goto(URL_ + file);
  await page.waitForSelector('#nav button');
  await page.waitForTimeout(1200);
  pages.push(page);
  return page;
}
/** Waits for the page's own errors to be read, then closes it. */
async function done(page, at) {
  const csp = await page.evaluate(() => window.__csp);
  ok(!page.errors.length, `${at}: no page errors`, page.errors.join('; '));
  ok(!csp.length, `${at}: no CSP violation`, csp.join('; '));
  await page.close();
}

const home = async (page) => { await page.click('#nav button:nth-child(2)'); await page.waitForTimeout(1600); };
const world = async (page) => { await page.click('#nav button:nth-child(1)'); await page.waitForTimeout(300); };
const log = (page) => page.evaluate(() => [...(window.replayCameras?.log ?? [])]);
const times = async (page, cmd) => (await log(page)).filter((c) => c === cmd).length;
const tile = (page, name) => page.locator('.hvc-tile', { has: page.locator('.hvc-head b', { hasText: name }) });
const press = async (page, name, text) => tile(page, name).getByRole('button', { name: `${text}, ${name}` }).click();
const held = (page) => page.evaluate(() => window.__pictures.size);
const showing = (page) => page.locator('.hvc img[src]').count();
const videos = (page) => page.locator('.hvc video').count();
const show = async (page, name) => { await press(page, name, 'Show picture'); await tile(page, name).locator('img[src]').waitFor(); };
const playing = async (page, name) => {
  await tile(page, name).locator('video').evaluate((v) => new Promise((r, no) => {
    if (!v.paused && v.currentTime > 0) return r();
    v.addEventListener('playing', () => r(), { once: true });
    setTimeout(() => no(new Error('the clip never played')), 15000);
  }));
  await page.waitForTimeout(100);
};
/** Shows a picture and a live view, so an ending has something to end. */
const start = async (page, name = 'Porch', other = 'Hallway') => {
  for (const n of [other, name]) if (await tile(page, n).getByRole('button', { name: `Show picture, ${n}` }).isVisible()) await show(page, n);
  await press(page, name, 'Watch live');
  await playing(page, name);
};
const hidden = async (page, what, stops) => {
  await page.waitForTimeout(700);
  ok(await held(page) === 0 && await showing(page) === 0, `${what}: every picture is hidden and its address revoked`, `${await held(page)} held, ${await showing(page)} shown`);
  ok(await videos(page) === 0 && await times(page, 'home_camera_stop') > stops && await page.evaluate(() => window.replayCameras.watching) === null, `${what}: the live view is stopped`);
  const watched = await times(page, 'home_camera_watch');
  await page.waitForTimeout(1500);
  ok(await times(page, 'home_camera_watch') === watched, `${what}: it is not started again`);
};

/** Text and buttons that run past the window or their own box, and parts that lie over each other. */
const faults = (page) => page.evaluate(() => {
  const out = [];
  const seen = [...document.querySelectorAll('.hv *, #nav button, #menu [data-handle]')].filter((e) => e.checkVisibility() && e.getClientRects().length);
  for (const e of seen) {
    const r = e.getBoundingClientRect();
    if (r.left < -1 || r.right > innerWidth + 1) out.push(`off the side: ${e.className || e.textContent}`);
    if (e.matches('button, h2, h3, .hvc p, .hvc span') && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline') out.push(`cut: ${e.textContent}`);
    const box = e.closest('.hvc-tile, .hv-card');
    if (box && box !== e) {
      const b = box.getBoundingClientRect();
      if (r.left < b.left - 1 || r.right > b.right + 1 || r.bottom > b.bottom + 1) out.push(`out of its card: ${e.className || e.textContent}`);
    }
  }
  const apart = (sel) => {
    const list = [...document.querySelectorAll(sel)].filter((e) => e.checkVisibility() && e.getClientRects().length);
    // As much as shows: what has scrolled out of the list is not lying over anything.
    const box = (e) => {
      const r = e.getBoundingClientRect(), v = e.closest('.hv-body')?.getBoundingClientRect();
      return v ? { left: r.left, right: r.right, top: Math.max(r.top, v.top), bottom: Math.min(r.bottom, v.bottom) } : r;
    };
    for (let i = 0; i < list.length; i++) for (let j = i + 1; j < list.length; j++) {
      const a = box(list[i]), b = box(list[j]);
      if (a.bottom <= a.top || b.bottom <= b.top) continue;
      if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1) out.push(`overlap: ${list[i].textContent.slice(0, 30)} / ${list[j].textContent.slice(0, 30)}`);
    }
  };
  apart('.hv-body > *');
  apart('.hvc-tile');
  apart('.hv button');
  const body = document.querySelector('.hv-body').getBoundingClientRect();
  for (const id of ['nav', 'menu']) {
    const n = document.getElementById(id).getBoundingClientRect();
    if (body.bottom > n.top + 1 && body.right > n.left && body.left < n.right) out.push(`#${id} lies over the lists`);
  }
  if (document.documentElement.scrollHeight > innerHeight + 1) out.push('the page scrolls');
  return [...new Set(out)];
});
const clean = async (page, what) => { const f = await faults(page); ok(!f.length, `${what}: nothing cut off or overlapping`, f.join('; ')); };
const shot = (page, name) => page.screenshot({ path: path.join(OUT, `cameras-${name}.png`) });

async function layouts(browser) {
  for (const [kind, file] of [['wallpaper', 'wallpaper.html'], ['app', '']]) {
    for (const [w, h, zoom] of [[1480, 920, 1], [960, 620, 1], [1480, 920, 1.2]]) {
      const tag = `${kind}-${w}${zoom === 1 ? '' : '-zoom'}`;
      const page = await open(browser, file, { w, h, zoom });
      ok((await log(page)).length === 0, `${tag}: nothing is asked of Blink while Home is closed`);
      await home(page);
      ok(await page.locator('.hvc-tile').count() === 4 && await times(page, 'home_cameras') === 1, `${tag}: four cameras, asked for once`);
      ok(await held(page) === 0 && await page.locator('.hvc img:visible, .hvc video').count() === 0 && await times(page, 'home_camera_picture') === 0, `${tag}: every picture starts hidden, and none is fetched`);
      const across = await page.locator('.hvc-grid').first().evaluate((g) => getComputedStyle(g).gridTemplateColumns.split(' ').length);
      const wide = await page.locator('.hvc').evaluate((c) => c.clientWidth - 36 > 520);
      ok(across === (wide ? 2 : 1), `${tag}: tiles are two across when there is room, one when narrow`, `${across} across`);
      await clean(page, `${tag} hidden`);
      await shot(page, `${tag}-hidden`);
      await show(page, 'Porch');
      await show(page, 'Back gate');
      await clean(page, `${tag} pictures`);
      await page.locator('.hv-body').evaluate((b) => (b.scrollTop = 0));
      await shot(page, `${tag}-pictures`);
      await press(page, 'Porch', 'Watch live');
      await page.locator('.hvc-wait').waitFor();
      ok(await page.locator('.hvc-wait').textContent() === 'Starting. This can take up to two minutes.', `${tag}: says it is starting`);
      await clean(page, `${tag} starting`);
      await shot(page, `${tag}-starting`);
      await playing(page, 'Porch');
      ok(await page.locator('.hvc-wait').count() === 0, `${tag}: the clip reaches playing, and the starting line goes`);
      await page.waitForTimeout(1200);
      ok(await page.locator('.hvc-tile.watching button:visible').allTextContents().then((t) => t.join('|') === 'Stop|Hide'), `${tag}: a live tile offers Stop and Hide`);
      const fit = await page.evaluate(() => {
        const tile = document.querySelector('.hvc-tile.watching');
        const body = document.querySelector('.hv-body').getBoundingClientRect();
        const seen = (e) => { const r = e.getBoundingClientRect(); return r.top >= body.top - 1 && r.bottom <= body.bottom + 1 && document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === e; };
        const grid = tile.parentElement.getBoundingClientRect();
        return { name: seen(tile.querySelector('.hvc-head b')), stop: seen(tile.querySelector('[data-key^="cam-stop"]')), full: Math.abs(tile.getBoundingClientRect().width - grid.width) < 2 && tile.querySelector('video').getBoundingClientRect().width > tile.getBoundingClientRect().width - 30, decoded: tile.querySelector('video').videoWidth };
      });
      ok(fit.name && fit.stop, `${tag}: the camera's name and Stop can be seen`, JSON.stringify(fit));
      ok(fit.full && fit.decoded > 0, `${tag}: the live view takes the whole card's width`, JSON.stringify(fit));
      await clean(page, `${tag} live`);
      await shot(page, `${tag}-live`);
      await press(page, 'Porch', 'Stop');
      await page.waitForTimeout(300);
      ok(await videos(page) === 0 && await times(page, 'home_camera_stop') === 1 && await tile(page, 'Porch').locator('img:visible').count() === 1, `${tag}: Stop ends it and the picture is back`);
      await done(page, tag);
    }
  }
}

async function rules(browser) {
  let page = await open(browser, 'wallpaper.html');
  ok(!page.asked.some((u) => /live-video|mpegts/.test(u)), 'the player is not loaded before Watch live');
  await home(page);
  const text = (name) => tile(page, name).locator('.hvc-head span').textContent();
  ok(await text('Porch') === 'Motion 12 min ago' && await text('Hallway') === 'Motion off' && await text('Back gate') === 'Battery low' && await text('Workshop') === 'Offline', 'each status line says only what is known');
  await show(page, 'Porch');
  ok((await tile(page, 'Porch').locator('.hvc-note').textContent()).startsWith('Taken 10 min ago'), 'a shown picture says when it was taken');
  ok((await tile(page, 'Porch').getByRole('button').allTextContents()).filter(Boolean).length > 0 && await tile(page, 'Porch').locator('button:visible').allTextContents().then((t) => t.join('|') === 'New picture|Watch live|Hide'), 'and offers New picture, Watch live and Hide');
  ok(await tile(page, 'Hallway').locator('button:visible').allTextContents().then((t) => t.join('|') === 'Show picture'), 'a hidden tile offers only Show picture');
  ok(await page.locator('.hvc img[src]').count() === 1 && await times(page, 'home_camera_picture') === 1, 'only the asked-for picture is fetched');
  const first = await tile(page, 'Porch').locator('img').getAttribute('src');
  await press(page, 'Porch', 'New picture');
  ok(await tile(page, 'Porch').getByRole('button', { name: 'Taking a picture…, Porch' }).count() === 1, 'New picture rests while it is taken');
  await page.waitForTimeout(1800);
  ok(await times(page, 'home_camera_snap') === 1 && await tile(page, 'Porch').locator('img').getAttribute('src') !== first && await held(page) === 1, 'the new picture replaces the old one, whose address is revoked');
  await press(page, 'Porch', 'Hide');
  ok(await held(page) === 0 && await showing(page) === 0, 'Hide hides it and revokes the address');

  // Home closes, the desktop is covered.
  await start(page);
  let stops = await times(page, 'home_camera_stop');
  await world(page);
  await hidden(page, 'Home closes', stops);
  const asked = (await log(page)).length;
  await page.evaluate(() => window.replayCameras.changed());
  await page.waitForTimeout(500);
  ok((await log(page)).length === asked, 'nothing is asked while Home is closed, even when the list changes');
  await home(page);
  ok(await held(page) === 0 && await page.locator('.hvc img:visible').count() === 0, 'opened again, every picture is hidden');
  await start(page);
  stops = await times(page, 'home_camera_stop');
  await page.evaluate(() => window.replayCameras.cover(true));
  await hidden(page, 'the desktop is covered', stops);
  const covered = (await log(page)).length;
  await page.evaluate(() => window.replayCameras.changed());
  await page.waitForTimeout(500);
  ok((await log(page)).length === covered, 'nothing is asked while the desktop is covered');
  await page.evaluate(() => window.replayCameras.cover(false));
  await page.waitForTimeout(500);
  ok(await page.locator('.hvc img:visible').count() === 0, 'uncovered, every picture is still hidden');

  // The switch.
  await page.click('[data-handle]');
  ok(await page.locator('#menu [data-layer]').allTextContents().then((t) => t.join('|') === 'Agents|Devices|Cameras|What agents said'), 'the menu has a Cameras switch next to Agents and Devices');
  await shot(page, 'menu');
  await page.click('[data-handle]');
  await start(page);
  stops = await times(page, 'home_camera_stop');
  await page.click('[data-handle]');
  await page.click('#menu [data-layer="cameras"]');
  await hidden(page, 'the switch goes off', stops);
  const off = (await log(page)).length;
  await page.evaluate(() => window.replayCameras.changed());
  await page.click('[data-handle]');
  await world(page);
  await home(page);
  ok(await page.locator('.hvc').count() === 0 && (await log(page)).length === off, 'off, there is no card and nothing is asked of Blink');
  await page.click('[data-handle]');
  await page.click('#menu [data-layer="cameras"]');
  await page.click('[data-handle]');
  await page.waitForTimeout(500);
  ok(await page.locator('.hvc-tile').count() === 4 && (await log(page)).length > off, 'on again, the card is back');

  // Arming.
  const system = (name) => page.locator('.hvc-part', { has: page.locator('h3', { hasText: name }) });
  const state = (name) => system(name).locator('.hvc-system b').textContent();
  ok(await state('Front') === 'Armed' && await state('Cabin') === 'Disarmed', 'each system says whether it is armed');
  await system('Cabin').getByRole('button', { name: 'Arm Cabin' }).click();
  await page.waitForTimeout(150);
  const before = [await state('Cabin'), await times(page, 'home_cameras_arm')];
  ok(before.join() === 'Disarmed,1', 'arming is one press, and shows nothing new until confirmed', before.join());
  await page.waitForTimeout(1200);
  ok(await state('Cabin') === 'Armed', 'then says Armed');
  await system('Front').getByRole('button', { name: 'Disarm Front' }).click();
  ok(await system('Front').locator('.hvc-say:visible').textContent() === "Disarm Front? Motion won't be recorded." && await times(page, 'home_cameras_arm') === 1, 'disarm asks first, and sends nothing');
  await clean(page, 'disarm question');
  await shot(page, 'disarm');
  await system('Front').getByRole('button', { name: 'Cancel' }).click();
  ok(await state('Front') === 'Armed' && await times(page, 'home_cameras_arm') === 1 && await system('Front').getByRole('button', { name: 'Disarm Front' }).isVisible(), 'Cancel leaves it armed');
  await page.waitForTimeout(5200);
  await system('Front').getByRole('button', { name: 'Disarm Front' }).click();
  await system('Front').locator('.hvc-system.hv-pick button', { hasText: 'Disarm' }).click();
  await page.waitForTimeout(150);
  const mid = [await state('Front'), await times(page, 'home_cameras_arm')];
  ok(mid.join() === 'Armed,2', 'the second press sends it, still shown as Armed', mid.join());
  await page.waitForTimeout(1200);
  ok(await state('Front') === 'Disarmed', 'Disarmed once confirmed');
  await page.evaluate(() => (window.replayCameras.fail.home_cameras_arm = 'Blink said the request failed.'));
  await system('Front').getByRole('button', { name: 'Arm Front' }).click();
  await page.waitForTimeout(600);
  ok(await state('Front') === 'Disarmed' && (await page.locator('.hvc').textContent()).includes('Blink said the request failed.'), 'a refused change keeps the old state and says why');

  // One live view, and every other way it ends.
  await start(page);
  const played = await times(page, 'home_camera_watch');
  stops = await times(page, 'home_camera_stop');
  await press(page, 'Hallway', 'Watch live');
  await playing(page, 'Hallway');
  const order = (await log(page)).filter((c) => /watch|camera_stop/.test(c)).slice(-2).join();
  ok(await videos(page) === 1 && await times(page, 'home_camera_watch') === played + 1 && order === 'home_camera_stop,home_camera_watch', 'one live view at a time: the first is stopped before the next', order);
  stops = await times(page, 'home_camera_stop');
  await press(page, 'Hallway', 'Hide');
  await page.waitForTimeout(400);
  ok(await videos(page) === 0 && await times(page, 'home_camera_stop') === stops + 1 && await tile(page, 'Hallway').locator('img:visible').count() === 0, 'Hide stops the live view and hides the picture');

  // The 15-second redraw.
  await start(page, 'Porch', 'Back gate');
  await page.evaluate(() => {
    const v = document.querySelector('.hvc video');
    window.__kept = { v, img: document.querySelector('.hvc img[src]'), src: document.querySelector('.hvc img[src]').src, broke: 0, loads: 0 };
    for (const e of ['pause', 'emptied']) v.addEventListener(e, () => window.__kept.broke++);
    window.__kept.img.addEventListener('load', () => window.__kept.loads++);
  });
  await page.locator('.hv-row', { hasText: 'ends in .42' }).getByRole('button').click();
  await page.locator('.hv-row .hv-pick button', { hasText: 'Camera' }).click();
  await tile(page, 'Back gate').getByRole('button', { name: 'Hide, Back gate' }).focus();
  await page.waitForTimeout(16000);
  const kept = await page.evaluate(() => { const k = window.__kept; return { video: k.v.isConnected, img: k.img.isConnected && k.img.src === k.src, broke: k.broke, loads: k.loads, focus: document.activeElement?.getAttribute('aria-label') }; });
  ok(kept.video && kept.broke === 0, 'a redraw does not interrupt the video', JSON.stringify(kept));
  ok(kept.img && kept.loads === 0, 'nor reload a picture', JSON.stringify(kept));
  ok(kept.focus === 'Hide, Back gate', 'nor move the focus', JSON.stringify(kept));

  // The app ends it.
  stops = await times(page, 'home_camera_stop');
  await page.evaluate(() => window.replayCameras.end());
  await page.waitForTimeout(600);
  ok(await videos(page) === 0 && (await tile(page, 'Porch').locator('.hvc-note').textContent()).includes('Live view ended.') && await times(page, 'home_camera_stop') === stops + 1, 'it stops when the app no longer names it, and says so');
  await page.waitForTimeout(1500);
  ok(await videos(page) === 0, 'and is not started again');
  await press(page, 'Porch', 'Watch live');
  await playing(page, 'Porch');
  await page.evaluate(() => { window.replayCameras.trouble = "Blink refused this PC's requests, so they have stopped."; window.replayCameras.end(); });
  await page.waitForTimeout(600);
  ok((await tile(page, 'Porch').locator('.hvc-note').textContent()).includes("Blink refused this PC's requests"), 'with the reason when there is one');
  ok(await page.locator('.hvc-tile').count() === 4 && await page.locator('.hvc-trouble:visible .hvc-say').count() === 1, 'trouble shows its sentence and keeps the list');
  await clean(page, 'trouble');
  await page.locator('.hv-body').evaluate((b) => (b.scrollTop = 0));
  await shot(page, 'trouble');
  const ins = await times(page, 'home_blink_sign_in');
  await page.getByRole('button', { name: 'Try again' }).click();
  await page.waitForTimeout(800);
  ok(await times(page, 'home_blink_sign_in') === ins + 1 && !(await page.isVisible('.hvc-trouble')), 'Try again calls home_blink_sign_in and the trouble goes');

  // Refusals.
  stops = await times(page, 'home_camera_stop');
  await page.evaluate(() => (window.replayCameras.fail.home_camera_watch = 'Live view waits until the game is over.'));
  await press(page, 'Porch', 'Watch live');
  await page.waitForTimeout(600);
  ok(await videos(page) === 0 && (await tile(page, 'Porch').locator('.hvc-note').textContent()).includes('waits until the game is over') && await times(page, 'home_camera_stop') === stops, 'a refused live view says why, and stops nobody else\'s');
  await press(page, 'Porch', 'Watch live');
  await press(page, 'Porch', 'Stop');
  await page.waitForTimeout(2500);
  ok(await videos(page) === 0 && await page.evaluate(() => window.replayCameras.watching) === null, 'Stop while it is starting leaves nothing running');
  await page.evaluate(() => (window.replayCameras.fail.home_camera_picture = 'This camera has no picture yet.'));
  await press(page, 'Workshop', 'Show picture');
  await page.waitForTimeout(500);
  ok((await tile(page, 'Workshop').locator('.hvc-note').textContent()) === 'This camera has no picture yet.', 'a camera with no picture says so');

  // A list that can't be read.
  await page.evaluate(() => { window.replayCameras.fail.home_cameras = 'No answer.'; window.replayCameras.changed(); });
  await page.waitForTimeout(600);
  ok(await page.locator('.hvc-tile').count() === 4 && (await page.locator('.hvc').textContent()).includes('No answer.'), 'a list that fails keeps the last one, and says why');
  await page.evaluate(() => window.replayCameras.changed());
  await page.waitForTimeout(600);
  ok(!(await page.locator('.hvc').textContent()).includes('No answer.'), 'until it reads again');

  // Signing out.
  await start(page);
  stops = await times(page, 'home_camera_stop');
  const out = page.locator('.hvc-foot');
  await out.getByRole('button', { name: 'Sign out' }).click();
  ok(await times(page, 'home_blink_sign_out') === 0 && await out.getByText('Sign out of Blink on this PC?').isVisible(), 'sign out asks once, in place');
  await page.locator('.hv-body').evaluate((b) => (b.scrollTop = b.scrollHeight));
  await clean(page, 'sign-out question');
  await shot(page, 'sign-out');
  await out.getByRole('button', { name: 'Cancel' }).click();
  ok(await times(page, 'home_blink_sign_out') === 0 && await videos(page) === 1, 'Cancel changes nothing');
  await out.getByRole('button', { name: 'Sign out' }).click();
  await out.getByRole('button', { name: 'Sign out' }).click();
  await hidden(page, 'signing out', stops);
  ok(await page.locator('.hvc-tile').count() === 0 && await page.locator('.hvc-out .hv-none').textContent() === SIGNED_OUT, 'signed out, the card says what it is');
  await done(page, 'rules');

  // Signed out by the app while watching.
  page = await open(browser, 'wallpaper.html');
  await home(page);
  await start(page);
  stops = await times(page, 'home_camera_stop');
  await page.evaluate(() => { window.replayCameras.signedOut = true; window.replayCameras.changed(); });
  await hidden(page, 'Blink signs out', stops);
  await done(page, 'signed out by Blink');

  // Starting signed out, in trouble, and without cameras.
  page = await open(browser, 'wallpaper.html', { mode: 'out' });
  await home(page);
  ok(await page.locator('.hvc-out .hv-none').textContent() === SIGNED_OUT && await page.locator('.hvc button:visible').allTextContents().then((t) => t.join() === 'Sign in'), 'signed out: one sentence and Sign in');
  await clean(page, 'signed out');
  await shot(page, 'signed-out');
  await page.getByRole('button', { name: 'Sign in' }).click();
  await page.waitForTimeout(800);
  ok(await page.locator('.hvc-tile').count() === 4, 'signing in brings the cameras');
  await done(page, 'signed out');
  page = await open(browser, 'wallpaper.html', { mode: 'trouble', w: 960, h: 620 });
  await home(page);
  ok(await page.locator('.hvc-tile').count() === 4 && await page.getByRole('button', { name: 'Try again' }).isVisible(), 'trouble from the start: sentence, Try again and the list');
  await clean(page, 'trouble at 960');
  await shot(page, 'trouble-960');
  await done(page, 'trouble');
  page = await open(browser, 'wallpaper.html', { mode: 'off' });
  await home(page);
  await page.click('[data-handle]');
  ok(await page.locator('.hvc, .hv-body.cams').count() === 0 && await page.locator('#menu [data-layer="cameras"]').count() === 0 && (await log(page)).length === 0, 'without the extra: no card, no switch, nothing asked');
  const loaded = page.asked.filter((u) => /live-video|mpegts|replay-clip\.bin$/.test(u));
  ok(!loaded.length, 'and the player is never loaded', loaded.join(' '));
  await done(page, 'no extra');
}

/** The rules that wait on the clock. */
async function timed(browser) {
  let page = await open(browser, 'wallpaper.html', { clock: true });
  await page.click('#nav button:nth-child(2)');
  await page.clock.runFor(2000);
  ok(await times(page, 'home_cameras') === 1, 'asked once on opening');
  await page.clock.fastForward(16_000);
  await page.clock.fastForward(16_000);
  await page.clock.runFor(1000);
  await world(page);
  await page.click('#nav button:nth-child(2)');
  await page.clock.runFor(1000);
  ok(await times(page, 'home_cameras') === 1, 'not again within 60 seconds, redraws and reopening included', `${await times(page, 'home_cameras')}`);
  await page.evaluate(() => window.replayCameras.changed());
  await page.clock.runFor(500);
  ok(await times(page, 'home_cameras') === 2, 'but at once when the app says it changed');
  for (let i = 0; i < 5; i++) await page.clock.fastForward(15_000);
  await page.clock.runFor(500);
  ok(await times(page, 'home_cameras') === 3, 'and again after a minute', `${await times(page, 'home_cameras')}`);
  await done(page, 'list timing');

  page = await open(browser, 'wallpaper.html', { clock: true });
  await home(page);
  await start(page);
  await page.clock.fastForward(4 * 60_000);
  await page.waitForTimeout(300);
  ok(await showing(page) === 2, 'pictures stay for the first 4 minutes');
  await press(page, 'Back gate', 'Show picture');
  await page.waitForTimeout(500);
  await page.clock.fastForward(4 * 60_000);
  await page.waitForTimeout(300);
  ok(await showing(page) === 3, 'a press starts the 5 minutes again');
  const stops = await times(page, 'home_camera_stop');
  // The replay keeps a view open past the app's 5 minutes, so the page's own rule is what ends it.
  if (!await videos(page)) {
    await press(page, 'Porch', 'Watch live');
    await playing(page, 'Porch');
  }
  await page.clock.fastForward(5 * 60_000 + 1000);
  await hidden(page, '5 minutes without a press', stops);
  await done(page, 'idle');
}

(async () => {
  const browser = await chromium.launch({ channel: 'chrome', args: ['--use-gl=swiftshader', '--enable-webgl', '--ignore-gpu-blocklist'] });
  const only = process.env.ONLY;
  for (const part of [layouts, rules, timed]) {
    if (only && part.name !== only) continue;
    try {
      await part(browser);
    } catch (e) {
      ok(false, `${part.name} ran to the end`, e.message.split('\n').slice(0, 6).join(' | '));
    }
  }
  await browser.close();
  console.log(failed ? `${failed} of ${count} failed` : `all ${count} ok`);
  process.exit(failed ? 1 : 0);
})();
