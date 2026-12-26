// Run after cargo test -p workbox-scad-ui web_link_preserves_pinned -- --nocapture.
// Pass the captured test log as the first argument. Only synthetic files are used.
import { readFile } from 'node:fs/promises';
import { strict as assert } from 'node:assert';
import { chromium } from 'playwright-core';
import { createServer } from 'vite';
import { unpackLink } from '../src/lib/files.ts';

const log = await readFile(process.argv[2], 'utf8');
const fixture = log.match(/^SCAD_SHARE_FIXTURE=(\S+)/m)?.[1];
assert.ok(fixture, 'Missing SCAD_SHARE_FIXTURE in Rust test output');
const { hash, origin, pathname } = new URL(fixture);
assert.equal(origin + pathname, 'https://makerworkbox.com/cad/');
const project = unpackLink(hash);
assert.equal(project.name, 'Bracket');
assert.equal(project.main, 'main.scad');
assert.equal(project.overrides.width, 8);
assert.equal(project.files['parts/size.scad'], 'depth=5;');
assert.equal(project.files['notes.md'], 'Ø12 × 5');
assert.equal(project.files['sample.stl'], undefined);

const server = await createServer({ server: { host: '127.0.0.1', port: 0, strictPort: false }, logLevel: 'error' });
let browser;
try {
  await server.listen();
  browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? 'msedge', timeout: 15000 });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  const site = server.resolvedUrls.local[0];
  await page.route('**/*', (route) => (route.request().url().startsWith(site) ? route.continue() : route.abort()));
  await page.goto(site + hash, { timeout: 15000 });
  await page.waitForFunction(
    () => {
      const dimensions = Array.from(document.querySelectorAll('.readout output'), (el) => Number(el.textContent));
      return dimensions.join(',') === '8,5,6';
    },
    null,
    { timeout: 20000 },
  );
  assert.equal(new URL(page.url()).hash, '');
  assert.deepEqual(errors, []);
  console.log('Web editor imported the Rust link and rendered 8 × 5 × 6 mm.');
} finally {
  await browser?.close();
  await server.close();
}
