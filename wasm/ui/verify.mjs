// Start a static server at wasm/dist and pass the editor URL as the first argument.
import { chromium } from '../../app/node_modules/playwright-core/index.mjs';
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || 'msedge' });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(15000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (msg) => {
    if (/invalid commandbuffer|validation error|not compatible with/.test(msg.text().toLowerCase()))
      errors.push(msg.text());
  });
  const download = async (action) => {
    const [file] = await Promise.all([page.waitForEvent('download'), action()]);
    return readFileSync(await file.path());
  };
  const ready = async (pattern) => page.locator('output').filter({ hasText: pattern }).waitFor();
  await page.goto(process.argv[2]);
  await ready(/Ready/);
  // Click the width slider in the 1280 x 800 desktop layout.
  await page.mouse.click(1125, 175);
  await page
    .locator('#file')
    .filter({ hasText: /Modified/ })
    .waitFor();
  await ready(/Ready/);
  const source = (await download(() => page.click('#save'))).toString();
  const width = Number(/width = (\d+);/.exec(source)[1]);
  assert.notEqual(width, 52);
  const stl = await download(() => page.selectOption('#export', 'stl'));
  assert.equal(stl.length, stl.readUInt32LE(80) * 50 + 84);
  let max = 0;
  for (let n = 96; n < stl.length; n += 50)
    max = Math.max(max, stl.readFloatLE(n), stl.readFloatLE(n + 12), stl.readFloatLE(n + 24));
  assert.equal(max, width);
  await page.mouse.click(200, 214);
  await page.keyboard.press('Control+a');
  await page.keyboard.insertText('cube([20, 10, 5]);');
  await ready(/Ready · 12 triangles/);
  const archive = await download(() => page.selectOption('#export', '3mf'));
  assert.equal(archive.readUInt16LE(0), 0x4b50);
  page.on('dialog', (dialog) => dialog.accept());
  await page.setInputFiles('#input', {
    name: 'test.scad',
    mimeType: 'text/plain',
    buffer: Buffer.from('circle(12);'),
  });
  await page
    .locator('#file')
    .filter({ hasText: /test.scad/ })
    .waitFor();
  await ready(/Ready/);
  const svg = await download(() => page.selectOption('#export', 'svg'));
  assert.match(svg.toString(), /<svg/);
  assert.deepEqual(errors, []);
  console.log('SCAD browser edit, parameter, mesh, archive and drawing checks passed.');
} finally {
  await browser.close();
}
