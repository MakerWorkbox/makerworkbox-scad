# SCAD browser editor

The WebGPU editor shares the native Rust code editor, parameter controls and viewport. A disposable worker renders SCAD and writes STL, 3MF, SVG and DXF files. Opening a file starts a new in-memory document. Save .scad downloads the main source with parameter changes applied. Keep any included files separately.

Use the [Windows build prerequisites](../../docs/building.md). From the repository root, run the following commands.

```powershell
cargo install --locked wasm-bindgen-cli --version 0.2.130 --bin wasm-bindgen
./tools/build-wasm.ps1 -Editor
python -m http.server 8301 --bind 127.0.0.1 --directory wasm/dist
```

Open http://127.0.0.1:8301/editor/ in a WebGPU browser. To run the interaction checks, open a second terminal and run the following commands.

```powershell
npm -C app ci
node wasm/ui/verify.mjs http://127.0.0.1:8301/editor/
```

When integrating the editor, serve the entire editor directory over HTTPS with the classic editor at its parent URL. Link Source to the matching revision. Use a same-origin frame for the Maker Workbox host. The browser editor handles ready, open, theme and queue actions. Keep the classic editor available for the full embedding API, library management, multi-file editing, and browsers without WebGPU.
