import init, { start, receive } from './makerworkbox_browser.js';

const main = document.querySelector('main');
const status = document.querySelector('[role=status]');
let app, module, changed = false, projectGeneration = 0;

globalThis.unsaved = dirty => { changed = dirty; };
addEventListener('beforeunload', event => {
  if (changed) { event.preventDefault(); event.returnValue = true; }
});

globalThis.download = (name, bytes) => {
  const a = document.createElement('a');
  a.download = name.split('/').pop();
  a.href = URL.createObjectURL(new Blob([bytes]));
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
};

// A fallback download has no completion event. Keep the unsaved warning
// until the browser confirms that a picked file has actually been written.
globalThis.saveProject = async (bytes, revision) => {
  const generation = projectGeneration;
  const data = bytes.slice();
  if (!window.showSaveFilePicker) {
    download('project.mwb', data);
    return;
  }
  try {
    const handle = await window.showSaveFilePicker({
      suggestedName: 'project.mwb',
      types: [{ description: 'Maker Workbox project', accept: { 'application/octet-stream': ['.mwb'] } }],
    });
    const stream = await handle.createWritable();
    await stream.write(data);
    await stream.close();
    if (generation === projectGeneration) app.saved(revision);
  } catch (e) {
    if (e.name !== 'AbortError' && confirm('Could not save the project. Download a copy instead?'))
      download('project.mwb', data);
  }
};

globalThis.chooseFile = folder => document.getElementById(folder ? 'folder' : 'files').click();
for (const input of document.querySelectorAll('input')) {
  input.onchange = async () => {
    const files = Array.from(input.files);
    input.value = '';
    if (!files.length) return;
    try {
      const project = input.id !== 'folder' && /\.mwb$/i.test(files[0].name);
      if (project && files[0].size > 66 * 1024 ** 2) throw Error('Choose a project up to 66 MB.');
      if (!project && (files.length > 1024 || files.reduce((n, f) => n + f.size, 0) > 50 * 1024 ** 2))
        throw Error('Choose up to 1,024 files totalling 50 MB or less.');
      let name = files[0].name, data;
      if (input.id === 'folder') {
        const paths = files.map(file => file.webkitRelativePath.split('/').slice(1).join('/'));
        const sources = paths.filter(path => /\.scad$/i.test(path));
        if (!sources.length) throw Error('Select a folder containing a SCAD file.');
        const entry = sources.length === 1 ? sources[0] :
          prompt('Which SCAD file should open?\n' + sources.join('\n'), sources.includes('main.scad') ? 'main.scad' : sources[0]);
        if (!entry) return;
        if (!sources.includes(entry)) throw Error('Choose a SCAD file from the folder.');
        const contents = Object.create(null);
        for (const [i, file] of files.entries()) contents[paths[i]] = Array.from(new Uint8Array(await file.arrayBuffer()));
        name = '';
        data = new TextEncoder().encode(JSON.stringify([entry, contents]));
      } else data = new Uint8Array(await files[0].arrayBuffer());
      if (changed && !confirm(project ? 'Discard your unsaved changes and open this project?' :
        'Replace the open SCAD source? Unsaved changes to that source will be lost.')) return;
      app.open(name, data);
      projectGeneration++;
    } catch (e) { alert(String(e)); }
  };
}

// A worker owns a single render. Cancelling a slow edit leaves the last good
// model in the viewport. Share the compiled module without sharing its memory.
const jobs = new Map();
globalThis.renderRequest = (id, ticket, request) => {
  jobs.get(id)?.cancel();
  let worker, deadline;
  const cancel = () => {
    clearTimeout(delay);
    clearTimeout(deadline);
    worker?.terminate();
    jobs.delete(id);
  };
  const finish = ({ vertices, indices, colors, pages, archive, error }) => {
    if (jobs.get(id)?.ticket !== ticket) return;
    cancel();
    receive(id, ticket, vertices ?? [], indices ?? [], colors ?? [], pages ?? 0, archive ?? [], error ?? '');
    app.repaint();
    document.body.dataset.preview = error ? 'error' : 'ready';
    if (error) console.error(error);
  };
  const delay = setTimeout(() => {
    try {
      worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
      worker.onmessage = e => finish(e.data);
      worker.onerror = e => finish({ error: e.message || 'Could not load the model worker.' });
      worker.postMessage({ module, request });
      deadline = setTimeout(() => finish({ error: 'The model took longer than 90 seconds to render.' }), 90000);
    } catch (e) { finish({ error: String(e) }); }
  }, 140);
  jobs.set(id, { cancel, ticket });
  document.body.dataset.preview = 'pending';
};

try {
  if (!navigator.gpu) throw Error('This editor needs WebGPU. Enable hardware acceleration in a browser with WebGPU support.');
  const response = await fetch(new URL('./workbox.wasm.gz', import.meta.url));
  if (!response.ok) throw Error('The app could not be downloaded. Reload this page to try again.');
  const bytes = await new Response(response.body.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
  module = await WebAssembly.compile(bytes);
  const wasm = await init({ module_or_path: module });
  wasm.__wasm_call_ctors();
  app = await start(document.querySelector('canvas'), location.hash.slice(1), matchMedia('(prefers-color-scheme:dark)').matches);
  main.hidden = true;
} catch (error) {
  status.textContent = String(error);
  console.error(error);
}
