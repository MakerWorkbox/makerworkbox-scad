import init, { start, customize } from './workbox_web.js';

const $ = (id) => document.getElementById(id);
const status = document.querySelector('output');
const notify = (data) => {
  if (parent !== window) parent.postMessage({ source: 'makerworkbox-scad', ...data }, location.origin);
};
let main = 'Bracket.scad',
  files = {},
  source = `/* [Dimensions in mm] */
width = 52; // [24:2:96]
depth = 32; // [20:60]
height = 8; // [4:24]
bore = 6; // [2:12]

/* [Hidden] */
$fn = 64;
difference() {
    union() {
        cube([width, depth, height]);
        cube([width, height, depth]);
    }
    for (x = [10, width - 10]) {
        translate([x, depth - 9, -1])
            cylinder(h = height + 2, d = bore);
        translate([x, height + 1, depth - 9])
            rotate([90, 0, 0])
                cylinder(h = height + 2, d = bore);
    }
}
`;
let editor,
  worker,
  timeout,
  debounce,
  dirty = false,
  busy = false;
const embedded = window !== parent;
const queue = $('queue'),
  formats = $('export'),
  render = $('render');
const theme = (dark) => {
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  editor?.dark(dark);
};
theme(!matchMedia('(prefers-color-scheme: light)').matches);

function stop() {
  clearTimeout(timeout);
  clearTimeout(debounce);
  worker?.terminate();
  worker = undefined;
  busy = false;
  render.textContent = 'Render';
  formats.disabled = queue.disabled = true;
}
function fail(message) {
  stop();
  status.textContent = message + (editor ? ' The view may show the last successful render.' : '');
}
function download(name, content) {
  const a = document.createElement('a');
  a.download = name.split('/').pop();
  a.href = URL.createObjectURL(new Blob([content]));
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 30000);
}
function run(request) {
  clearTimeout(debounce);
  busy = true;
  formats.disabled = queue.disabled = true;
  render.textContent = 'Cancel';
  status.textContent = request.format ? 'Exporting…' : 'Rendering…';
  const current = (worker ??= new Worker('./worker.js', { type: 'module' }));
  timeout = setTimeout(() => fail('Operation timed out. Try a simpler model.'), 45000);
  current.onerror = () => {
    if (current === worker) fail('The renderer stopped. Select Render to retry.');
  };
  current.onmessage = ({ data }) => {
    if (current !== worker) return;
    clearTimeout(timeout);
    if (data.error) return fail(data.error);
    busy = false;
    render.textContent = 'Render';
    formats.disabled = false;
    if (data.bytes) {
      const name = main.replace(/\.scad$/i, '.' + data.format);
      if (data.queue) notify({ type: 'action', action: 'queue', name, data: data.bytes.buffer });
      else download(name, data.bytes);
      status.textContent = data.queue ? 'Sent to queue' : name;
    } else {
      editor.model(data.vertices, data.indices, data.colors);
      formats.length = 1;
      for (const f of data.planar ? ['svg', 'dxf'] : ['3mf', 'stl'])
        formats.add(new Option(f.toUpperCase(), f));
      status.textContent = [data.log, 'Ready · ' + data.indices.length / 3 + ' triangles']
        .filter(Boolean)
        .join('\n');
    }
    queue.disabled = !formats.querySelector('[value="stl"]');
  };
  current.postMessage(request);
}
function refresh() {
  run({ main, files: { ...files, [main]: source } });
}
function title() {
  $('file').textContent = main + (dirty ? ' • Modified' : '');
}
globalThis.edited = (effective) => {
  stop();
  dirty = true;
  source = effective;
  title();
  status.textContent = 'Updating…';
  debounce = setTimeout(refresh, 350);
};
function open(path, inputs, parameters) {
  path ??= Object.hasOwn(inputs, 'main.scad')
    ? 'main.scad'
    : Object.keys(inputs).find((name) => /\.scad$/i.test(name));
  let text = inputs[path];
  if (text instanceof Uint8Array) text = new TextDecoder('utf-8', { fatal: true }).decode(text);
  if (typeof text !== 'string' || text.length > 1000000) throw Error('Choose a SCAD source file up to 1 MB.');
  if (parameters) text = customize(text, JSON.stringify(parameters));
  if (dirty && !confirm('Discard changes to ' + main + '?')) throw Error('Open cancelled.');
  stop();
  main = path;
  files = inputs;
  source = text;
  dirty = false;
  editor.open(text);
  title();
  refresh();
}
window.addEventListener('beforeunload', (e) => {
  if (dirty) {
    e.preventDefault();
    e.returnValue = true;
  }
});
$('input').onchange = async (e) => {
  const file = e.target.files[0];
  e.target.value = '';
  if (file)
    try {
      if (file.size > 1000000) throw Error('Choose a SCAD source file up to 1 MB.');
      open(file.name, { [file.name]: await file.text() });
    } catch (error) {
      status.textContent = error.message;
    }
};
$('open').onclick = () => $('input').click();
$('save').onclick = () => {
  download(main, source);
  status.textContent = 'Download requested. Check your downloads before closing.';
};
render.onclick = () => (busy ? fail('Cancelled') : refresh());
formats.onchange = () => {
  const format = formats.value;
  formats.selectedIndex = 0;
  if (format) run({ format });
};
let queueFormat = 'stl';
queue.onclick = () => run({ format: queueFormat, queue: true });
$('open').disabled = $('save').disabled = true;
try {
  const wasm = await init();
  wasm.__wasm_call_ctors();
  editor = await start(
    document.querySelector('canvas'),
    source,
    document.documentElement.dataset.theme === 'dark',
  );
  title();
  $('open').disabled = $('save').disabled = render.disabled = false;
  refresh();
  if (embedded) {
    addEventListener('message', (e) => {
      if (e.origin !== location.origin || e.source !== parent || !e.data) return;
      const d = e.data;
      if (d.type === 'theme') theme(d.theme === 'dark');
      if (d.type === 'actions') {
        const action = d.actions.find((a) => a.action === 'queue' && ['stl', '3mf'].includes(a.format));
        queue.hidden = !action;
        if (action) queueFormat = action.format;
      }
      if (d.type === 'open') {
        try {
          open(d.main, d.files, d.parameters);
          if (d.theme) theme(d.theme === 'dark');
          notify({ type: 'reply', id: d.id, ok: true });
        } catch (error) {
          notify({ type: 'reply', id: d.id, ok: false, error: error.message });
        }
      }
    });
    notify({ type: 'ready' });
  }
} catch (error) {
  console.error(error);
  fail('This browser could not start the 3D view. Open the classic editor.');
}
