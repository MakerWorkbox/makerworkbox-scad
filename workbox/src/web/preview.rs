//! A browser worker owns SCAD and mesh generation. Only the newest request for
//! each viewport may change the displayed mesh.
use crate::{
    baseplate::{Baseplate, Segment},
    bin::Bin,
    cases,
    labels::Label,
    layout::Layout,
    project,
    queue::{Batch, Bed},
};
use eframe::egui;
use scad_engine::{Color, Engine, Geometry, Mesh};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;

#[derive(Serialize, Deserialize)]
pub enum Request {
    Bin(Bin),
    Layout(Layout),
    Baseplate(Baseplate, Vec<Segment>, Option<f64>),
    Case(cases::Design, cases::Part, u8, bool, Option<Box<Layout>>),
    Queue(String, usize),
    Label(Label),
    Source(std::collections::BTreeMap<String, Vec<u8>>, String),
}
type Model = Result<Arc<Geometry>, String>;
#[derive(Default)]
struct Slot {
    ticket: u32,
    result: Option<(Model, usize, Vec<u8>)>,
}
thread_local! {
    static SLOTS:RefCell<Vec<Slot>>=const{RefCell::new(Vec::new())};
}
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace=globalThis)]
    fn renderRequest(id: usize, ticket: u32, request: &str);
    #[wasm_bindgen(js_namespace=globalThis)]
    fn deliver(vertices: &[f64], indices: &[u32], colors: &[u32], pages: usize, archive: &[u8]);
}
pub struct Preview {
    id: usize,
    ctx: egui::Context,
    revision: std::cell::Cell<u64>,
}
impl Preview {
    pub fn context(&self) -> egui::Context {
        self.ctx.clone()
    }
    pub fn wake(&self) {
        self.ctx.request_repaint();
    }
    pub fn new(ctx: egui::Context) -> Self {
        let id = SLOTS.with_borrow_mut(|s| {
            s.push(Slot::default());
            s.len() - 1
        });
        Self {
            id,
            ctx,
            revision: std::cell::Cell::new(0),
        }
    }
    pub fn cancel(&self, revision: u64) {
        self.revision.set(revision);
        SLOTS.with_borrow_mut(|s| {
            let slot = &mut s[self.id];
            slot.ticket = slot.ticket.wrapping_add(1);
            slot.result = None;
        });
    }
    pub fn start(&self, revision: u64, request: Request) -> Result<(), String> {
        self.cancel(revision);
        let data = serde_json::to_string(&request).map_err(|e| e.to_string())?;
        let ticket = SLOTS.with_borrow(|s| s[self.id].ticket);
        renderRequest(self.id, ticket, &data);
        self.ctx.request_repaint();
        Ok(())
    }
    pub fn poll(&self, revision: u64) -> Option<(Model, (usize, Vec<u8>))> {
        if self.revision.get() != revision {
            return None;
        }
        SLOTS
            .with_borrow_mut(|s| s[self.id].result.take())
            .map(|(m, p, a)| (m, (p, a)))
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel(0);
    }
}
#[wasm_bindgen]
pub fn receive(
    id: usize,
    ticket: u32,
    v: Vec<f64>,
    i: Vec<u32>,
    colors: Vec<u32>,
    pages: usize,
    archive: Vec<u8>,
    error: String,
) {
    SLOTS.with_borrow_mut(|slots| {
        let Some(slot) = slots.get_mut(id).filter(|s| s.ticket == ticket) else {
            return;
        };
        let result = if !error.is_empty() {
            Err(error)
        } else {
            let vertices = v.chunks_exact(3).map(|a| [a[0], a[1], a[2]]).collect();
            let triangles = i.chunks_exact(3).map(|a| [a[0], a[1], a[2]]).collect();
            Ok(Arc::new(Geometry::Solid(Mesh {
                vertices,
                triangles,
                colors: colors.into_iter().map(Color).collect(),
                surfaces: None,
            })))
        };
        slot.result = Some((result, pages, archive));
    });
}

#[wasm_bindgen]
pub fn generate(request: &str) -> Result<(), String> {
    let mut engine = Engine::default();
    let mut pages = 1;
    let mut archive = std::io::Cursor::new(Vec::new());
    let cancel = &|| false;
    let geometry = match serde_json::from_str(request).map_err(|e| e.to_string())? {
        Request::Bin(bin) => bin.render(&mut engine, cancel)?,
        Request::Baseplate(plate, parts, layer) => plate.render(parts, layer, cancel)?,
        Request::Layout(plan) => plan.render_context(&mut engine, cancel)?,
        Request::Case(case, part, angle, hardware, layout) => {
            let model = case.render(&mut engine, part, angle, hardware, cancel)?;
            if let Some(plan) = layout {
                case.check_plan(&plan)?;
                let bins = plan.render_context(&mut engine, cancel)?;
                case.with_bins(model, &bins, part)?
            } else {
                model
            }
        }
        Request::Queue(data, page) => {
            let p = project::decode(data.as_bytes())?;
            let batch = Batch::build(
                &mut engine,
                p.jobs.clone(),
                Bed::new(p.printer.as_ref()),
                cancel,
            )?;
            pages = batch.count();
            if pages > 36 {
                return Err("Split the queue into projects of up to 36 plates.".into());
            }
            batch.archive(&p, &mut archive).map_err(|e| e.to_string())?;
            batch.plate(page)?
        }
        Request::Label(label) => {
            let jobs = vec![crate::queue::Job::Label {
                label: Box::new(label),
                copies: 1,
            }];
            Batch::preview(&mut engine, jobs, Bed::new(None), cancel)?.label_face()?
        }
        Request::Source(files, settings) => {
            let (doc, values) = customizer_runtime::Document::reopen_files(files, &settings)?;
            doc.render(&values, false, cancel)?
                .rendered
                .geometry
                .ok_or("No geometry.")?
        }
    };
    let flat;
    let mesh = match &*geometry {
        Geometry::Solid(m) => m,
        Geometry::Flat(s) => {
            pages = 0;
            archive = std::io::Cursor::new(
                scad_engine::write_shape(s, scad_engine::Format::Svg)
                    .ok_or("Cannot export this drawing as SVG.")?,
            );
            flat = s.to_mesh();
            &flat
        }
    };
    if mesh.triangles.is_empty() {
        return Err("No geometry.".into());
    }
    let colors: Vec<_> = mesh.colors.iter().map(|c| c.0).collect();
    deliver(
        mesh.vertices.as_flattened(),
        mesh.triangles.as_flattened(),
        &colors,
        pages,
        archive.get_ref(),
    );
    Ok(())
}
