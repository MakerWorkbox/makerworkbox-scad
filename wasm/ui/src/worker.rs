//! Run only inside the disposable model worker. Retain exact geometry for export.
use scad_engine::{Engine, Format, Geometry, Job, MemoryFiles, Options, write_mesh, write_shape};
use std::sync::Arc;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct Evaluator {
    files: MemoryFiles,
    geometry: Option<Arc<Geometry>>,
}

#[wasm_bindgen]
impl Evaluator {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, path: &str, data: Vec<u8>) {
        self.files.insert(path, data);
    }

    pub fn render(&mut self, path: &str) -> Result<(), JsValue> {
        self.geometry = None;
        let result = Engine::default().render(&Job {
            path,
            files: &self.files,
            overrides: &[],
            options: Options::default(),
            cancelled: &|| false,
        });
        let log = result.log().map(|line| line.text).collect::<Vec<_>>().join("\n");
        if result.aborted || result.has_errors() {
            return Err(log.into());
        }
        let geometry =
            result.rendered.geometry.filter(|g| !g.is_empty()).ok_or_else(|| format!("No geometry. {log}"))?;
        let flat;
        let (mesh, planar) = match &*geometry {
            Geometry::Solid(m) => (m, false),
            Geometry::Flat(s) => {
                flat = s.to_mesh();
                (&flat, true)
            }
        };
        let colors = mesh.colors.iter().map(|c| c.0).collect::<Vec<_>>();
        deliver(mesh.vertices.as_flattened(), mesh.triangles.as_flattened(), &colors, planar, &log);
        self.geometry = Some(geometry);
        Ok(())
    }

    pub fn export(&self, extension: &str) -> Result<Vec<u8>, JsValue> {
        let format = match extension {
            "stl" => Format::StlBinary,
            "3mf" => Format::ThreeMf,
            "svg" => Format::Svg,
            "dxf" => Format::Dxf,
            _ => return Err("Unknown format".into()),
        };
        match self.geometry.as_deref() {
            Some(Geometry::Solid(mesh)) => write_mesh(mesh, format),
            Some(Geometry::Flat(shape)) => write_shape(shape, format),
            None => None,
        }
        .ok_or_else(|| "Render a model before exporting.".into())
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = globalThis)]
    fn deliver(vertices: &[f64], indices: &[u32], colors: &[u32], planar: bool, log: &str);
}
