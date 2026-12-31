import init, { generate } from './makerworkbox_browser.js';
globalThis.deliver = (vertices, indices, colors, pages, archive) => {
  const mesh = { vertices: vertices.slice(), indices: indices.slice(), colors: colors.slice(), archive: archive.slice() };
  postMessage({ ...mesh, pages }, Object.values(mesh).map(a => a.buffer));
};
onmessage = async ({ data }) => {
  try {
    const wasm = await init({ module_or_path: data.module });
    wasm.__wasm_call_ctors();
    generate(data.request);
  } catch (e) { postMessage({ error: String(e) || 'The model could not be rendered.' }); }
};
