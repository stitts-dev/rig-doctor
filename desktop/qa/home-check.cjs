// Checks the home view and the way to and from it, in the wallpaper's page and the app's, against
// the replay backend. Needs Playwright, as overlap-check.cjs does. Run `pnpm dev`, then
// `node qa/home-check.cjs [outDir]`. Exit code 1 if anything fails. Screenshots go to outDir.
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

const URL = process.env.GLOBE_URL || 'http://127.0.0.1:1420/';
const OUT = path.resolve(process.argv[2] || 'qa-out');
fs.mkdirSync(OUT, { recursive: true });
let failed = 0;
const ok = (yes, what, more = '') => {
  if (!yes) failed++;
  console.log(`${yes ? 'ok  ' : 'FAIL'} ${what}${yes || !more ? '' : `: ${more}`}`);
};

async function open(browser, page_, w, h, patch = '') {
  const page = await browser.newPage({ viewport: { width: w, height: h } });
  page.errors = [];
  page.on('pageerror', (e) => page.errors.push(String(e)));
  // Home as the usual build has it. qa/cameras-check.cjs checks it with cameras.
  await page.addInitScript(() => localStorage.setItem('mock.cameras', 'off'));
  await page.route('**/src/backend.ts*', async (route) => {
    const r = await route.fetch();
    route.fulfill({ response: r, body: (await r.text()) + '\n' + patch });
  });
  await page.goto(URL + page_);
  await page.waitForSelector('#nav button');
  await page.waitForTimeout(1500);
  return page;
}
const home = async (page) => {
  await page.click('#nav button:nth-child(2)');
  await page.waitForTimeout(1500);
};
const row = (page, text) => page.locator('.hv-row', { hasText: text });

/** Text and buttons that run past the window or their own box, and buttons that lie over each other. */
const faults = (page) => page.evaluate(() => {
  const out = [];
  const seen = [...document.querySelectorAll('.hv *, #nav button, #menu [data-handle]')].filter((e) => e.checkVisibility() && e.getClientRects().length);
  for (const e of seen) {
    const r = e.getBoundingClientRect();
    if (r.left < -1 || r.right > innerWidth + 1) out.push(`off the side: ${e.className || e.textContent}`);
    if (e.matches('button') && e.scrollWidth > e.clientWidth + 1) out.push(`cut button: ${e.textContent}`);
  }
  const body = document.querySelector('.hv-body').getBoundingClientRect();
  for (const id of ['nav', 'menu']) {
    const n = document.getElementById(id).getBoundingClientRect();
    if (body.bottom > n.top + 1 && body.right > n.left && body.left < n.right) out.push(`#${id} lies over the lists`);
  }
  if (document.documentElement.scrollHeight > innerHeight + 1) out.push('the page scrolls');
  return out;
});

(async () => {
  const browser = await chromium.launch({ args: ['--use-gl=swiftshader', '--enable-webgl', '--ignore-gpu-blocklist'] });
  for (const [name, file] of [['wallpaper', 'wallpaper.html'], ['app', '']]) {
    for (const [w, h] of [[1480, 920], [960, 620]]) {
      const page = await open(browser, file, w, h);
      const at = `${name} ${w}x${h}`;
      ok(await page.getAttribute('#nav button:nth-child(1)', 'aria-pressed') === 'true', `${at}: opens on the world`);
      await page.screenshot({ path: path.join(OUT, `${name}-${w}-world.png`) });
      await home(page);
      await page.screenshot({ path: path.join(OUT, `${name}-${w}-home.png`) });
      const f = await faults(page);
      ok(!f.length, `${at}: nothing cut off or covered`, f.join('; '));
      ok(await page.evaluate(() => { const b = document.querySelector('#nav button').getBoundingClientRect(); return document.elementFromPoint(b.x + 5, b.y + 5)?.closest('#nav') != null; }), `${at}: the switch can be clicked in the home view`);
      await page.click('#nav button:nth-child(1)');
      ok(await page.evaluate(() => !document.body.classList.contains('in') && document.getElementById('home').inert), `${at}: World goes back, and the home view is out of reach`);
      ok(!page.errors.length, `${at}: no errors`, page.errors.join('; '));
      await page.close();
    }
  }

  // With the mouse alone, on the wallpaper.
  let page = await open(browser, 'wallpaper.html', 1480, 920);
  await home(page);
  ok(await page.isHidden('[data-key="yes"]'), 'nothing is asked before Find devices is pressed');
  ok(await page.locator('#home input, #home textarea').count() === 0, 'nothing on the wallpaper asks for the keyboard');
  await row(page, 'ends in .42').getByRole('button').click();
  ok(await page.locator('.hv-row .hv-pick button').first().textContent() === 'Camera', 'the likely answer comes first');
  await page.screenshot({ path: path.join(OUT, 'wallpaper-naming.png') });
  await page.waitForTimeout(16000);
  ok(await page.locator('.hv-row .hv-pick').count() === 1, 'the choices survive the 15-second refresh');
  await page.locator('.hv-row .hv-pick button', { hasText: 'Camera' }).click();
  await page.waitForTimeout(300);
  ok(await page.locator('.hv-group', { hasText: 'Cameras' }).locator('.hv-row b').textContent() === 'Camera', 'named Camera, under Cameras');
  await row(page, 'ends in .57').getByRole('button').click();
  await page.locator('.hv-row .hv-pick button', { hasText: 'Camera' }).click();
  await page.waitForTimeout(300);
  ok(await page.locator('.hv-row b', { hasText: 'Camera 2' }).count() === 1, 'the next one is Camera 2');
  await row(page, 'sample-phone').getByRole('button').click();
  await page.locator('.hv-row .hv-pick button', { hasText: 'Light' }).click();
  await page.waitForTimeout(300);
  ok(await page.locator('.hv-group', { hasText: 'Lights' }).locator('.hv-row b').allTextContents().then((t) => t.join() === 'sample-phone'), 'saying what a named device is keeps its name');
  await row(page, 'Camera 2').getByRole('button').click();
  await page.locator('.hv-row .hv-pick button', { hasText: 'Light' }).click();
  await page.waitForTimeout(300);
  ok(await page.locator('.hv-group', { hasText: 'Lights' }).locator('.hv-row b').allTextContents().then((t) => t.includes('Light')), 'a name that only said what it was follows the change');
  await page.click('[data-key="find"]');
  ok((await page.textContent('.hv-say')).includes('Is this your home network?'), 'the first look asks whether this is home');
  await page.screenshot({ path: path.join(OUT, 'wallpaper-ask.png') });
  await page.click('[data-key="yes"]');
  ok(await page.getAttribute('[data-key="find"]', 'aria-disabled') === 'true', 'Find devices rests while it looks');
  await page.waitForTimeout(1800);
  ok((await page.textContent('.hv-say')).includes('Found 1 new device'), 'says what it found');
  ok(await row(page, 'Looks like a light').textContent().then((t) => t.includes('Supports Matter')), 'a guess reads as a guess');
  await page.screenshot({ path: path.join(OUT, 'wallpaper-found.png') });
  const [box] = await Promise.all([page.waitForEvent('popup'), row(page, 'Looks like a light').getByRole('button').click().then(() => page.locator('.hv-row .hv-pick button', { hasText: 'Type' }).click())]);
  await box.setViewportSize({ width: 380, height: 214 });
  await box.waitForTimeout(800);
  await box.screenshot({ path: path.join(OUT, 'naming.png') });
  ok(await box.evaluate(() => document.activeElement.id === 'name' && document.documentElement.scrollHeight <= innerHeight), 'the naming box is ready to type in and fits');
  ok(await box.isChecked('[value="light"]'), 'the naming box starts on the likely answer');
  ok((await box.textContent('label[for="name"]')).includes('.61'), 'and says which device it is for');
  await box.close();
  const [again] = await Promise.all([page.waitForEvent('popup'), row(page, 'sample-phone').getByRole('button').click().then(() => page.locator('.hv-row .hv-pick button', { hasText: 'Type' }).click())]);
  await again.waitForTimeout(800);
  ok(await again.inputValue('#name') === 'sample-phone', 'renaming starts from the name it has');
  await again.close();
  await page.click('[data-handle]');
  ok(await page.locator('#menu [role="switch"][data-layer]').count() === 3, "the menu shows only the home view's switches there");
  for (const l of ['agents', 'devices']) await page.click(`#menu [data-layer="${l}"]`);
  ok((await page.textContent('.hv-body')).includes('Both lists are turned off') && await page.isVisible('#nav'), 'with both lists off it says how to turn them on');
  await page.click('#nav button:nth-child(1)');
  await page.click('#nav button:nth-child(2)');
  await page.click('[data-handle]');
  await page.click('#menu [data-layer="devices"]');
  ok(await page.locator('.hv-devices').count() === 1, 'and they can be turned on again');
  await page.close();

  // By keyboard, in the app's window.
  page = await open(browser, '', 1480, 920);
  const left = () => page.evaluate(() => document.getElementById('app').classList.contains('left-open'));
  if (!await left()) await page.click('#dockLeft');
  await home(page);
  await page.focus('[data-key="name-2"]');
  await page.keyboard.press('Enter');
  ok(await page.evaluate(() => document.activeElement.dataset.key) === 'kind', 'Name it moves to the choices');
  await page.keyboard.press('Escape');
  ok(await page.evaluate(() => document.activeElement.dataset.key === 'name-2' && document.body.classList.contains('in')), 'Escape closes the choices and stays');
  await page.keyboard.press('Escape');
  ok(await page.evaluate(() => !document.body.classList.contains('in') && document.activeElement.closest('#nav') != null), 'Escape again goes back to the world and keeps the focus');
  ok(await left(), 'and leaves the side panel as it was');
  await page.click('[data-handle]');
  await page.click('[data-group="Space"]');
  await page.screenshot({ path: path.join(OUT, 'app-menu.png') });
  await page.click('[data-layer="moon"]');
  ok((await page.textContent('[data-group="Space"]')).includes('4 of 5'), 'the group counts what is on');
  ok(await page.evaluate(() => document.activeElement.dataset.layer) === 'moon', 'and keeps its place');
  await page.close();

  // A slow look at the devices that comes back after a name was given.
  page = await open(browser, 'wallpaper.html', 1480, 920, `;window.__hold = (ms) => { const f = structuredClone; let once = true; window.structuredClone = (x) => { if (once && x === homeDevices) { once = false; const old = f(x); return { then: (r) => setTimeout(() => r(old), ms) }; } return f(x); }; };`);
  await page.evaluate(() => window.__hold(3000));
  await page.click('#nav button:nth-child(2)');
  await page.waitForTimeout(300);
  await page.click('[data-key="name-2"]');
  await page.locator('.hv-row .hv-pick button', { hasText: 'Camera' }).click();
  await page.waitForTimeout(4000);
  ok(await page.locator('.hv-row b').filter({ hasText: /^Camera$/ }).count() === 1, 'a late answer does not undo a new name');
  await page.close();

  // Many devices, a hostile name, and nothing at all.
  const many = `;for (let i = 10; i < 45; i++) homeDevices.push(device(i, i === 10 ? "<b>x</b>" : "a-device-with-a-rather-long-network-name-number-" + i));`;
  page = await open(browser, 'wallpaper.html', 1480, 920, many);
  await home(page);
  ok(await page.locator('.hv-row b').filter({ hasText: '<b>x</b>' }).count() === 1, 'a name is only ever text');
  const f = await faults(page);
  ok(!f.length && await page.evaluate(() => { const b = document.querySelector('.hv-body'); return b.scrollHeight > b.clientHeight; }), '40 devices scroll inside the page', f.join('; '));
  await page.screenshot({ path: path.join(OUT, 'wallpaper-many.png') });
  await page.close();
  page = await open(browser, 'wallpaper.html', 1480, 920, ';homeDevices.length = 0;');
  await home(page);
  ok((await page.textContent('.hv-devices')).includes('No devices seen yet'), 'an empty list says what to do');
  await browser.close();
  console.log(failed ? `${failed} failed` : 'all ok');
  process.exit(failed ? 1 : 0);
})();
