import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = join(root, 'wasm/dist/workbox');
mkdirSync(dir, { recursive: true });
copyFileSync(join(root, 'workbox/src/favicon-32.png'), join(dir, 'favicon-32.png'));
const packed = gzipSync(readFileSync(join(root, 'target/browser/makerworkbox_browser_bg.wasm')), {level: 9});
if (packed.length > 25 * 1024 * 1024) throw Error('Workbox exceeds the asset size limit.');
writeFileSync(join(dir, 'workbox.wasm.gz'), packed);
copyFileSync(join(root, 'target/browser/makerworkbox_browser.js'), join(dir, 'makerworkbox_browser.js'));
for (const name of ['index.html', 'app.js', 'worker.js']) copyFileSync(join(root, 'workbox/web/public', name), join(dir, name));
