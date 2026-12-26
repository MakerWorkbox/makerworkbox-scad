import init, { Evaluator } from './workbox_web.js';

const ready = init().then((wasm) => wasm.__wasm_call_ctors());
let model;
globalThis.deliver = (vertices, indices, colors, planar, log) => {
  // Only transfer the visible spans, never the backing WebAssembly memory.
  const mesh = { vertices: vertices.slice(), indices: indices.slice(), colors: colors.slice() };
  postMessage(
    { ...mesh, planar, log },
    Object.values(mesh).map((array) => array.buffer),
  );
};
onmessage = async ({ data }) => {
  try {
    await ready;
    if (data.format) {
      const bytes = model.export(data.format);
      postMessage({ bytes, ...data }, [bytes.buffer]);
      return;
    }
    model?.free();
    model = new Evaluator();
    for (const [name, value] of Object.entries(data.files)) {
      model.insert(name, typeof value === 'string' ? new TextEncoder().encode(value) : new Uint8Array(value));
    }
    model.render(data.main);
  } catch (e) {
    postMessage({ error: String(e) || 'The model could not be rendered.' });
  }
};
