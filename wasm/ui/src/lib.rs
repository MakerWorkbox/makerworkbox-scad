//! Browser host for the same editor, property controls and camera as the desktop.
mod worker;
use eframe::egui::{self, Panel, ScrollArea, Ui};
use scad_engine::{
    Color, Geometry, Mesh,
    syntax::{
        FileId,
        customizer::{Literal, Parameter, parameters},
        parse,
    },
};
use std::{collections::BTreeMap, sync::Arc};
use wasm_bindgen::prelude::*;
use workbox_scad_ui::{SourceEditor, parameter_list, parameter_source};
use workbox_ui::theme;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = globalThis)]
    fn edited(effective: &str);
}

#[wasm_bindgen]
pub struct Browser(eframe::WebRunner);

#[wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement, source: String, dark: bool) -> Result<Browser, JsValue> {
    let runner = eframe::WebRunner::new();
    runner
        .start(
            canvas,
            eframe::WebOptions { depth_buffer: 32, ..Default::default() },
            Box::new(move |cc| {
                theme::install(&cc.egui_ctx);
                cc.egui_ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
                let mut app = Editor { ctx: cc.egui_ctx.clone(), ..Default::default() };
                app.load(source);
                Ok(Box::new(app))
            }),
        )
        .await?;
    Ok(Browser(runner))
}

#[wasm_bindgen]
impl Browser {
    pub fn open(&self, source: String) {
        if let Some(mut app) = self.0.app_mut::<Editor>() {
            app.load(source)
        }
    }
    pub fn dark(&self, dark: bool) {
        if let Some(app) = self.0.app_mut::<Editor>() {
            app.ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        }
    }
    pub fn model(&self, v: Vec<f64>, i: Vec<u32>, colors: Vec<u32>) {
        if let Some(mut app) = self.0.app_mut::<Editor>() {
            let vertices: Vec<_> = v.chunks_exact(3).map(|a| [a[0], a[1], a[2]]).collect();
            if i.iter().any(|&n| n as usize >= vertices.len()) || colors.len() != i.len() / 3 {
                return;
            }
            let triangles = i.chunks_exact(3).map(|a| [a[0], a[1], a[2]]).collect();
            app.pending =
                Some(Mesh { vertices, triangles, colors: colors.into_iter().map(Color).collect(), surfaces: None });
            app.ctx.request_repaint();
        }
    }
}

#[derive(Default)]
struct Editor {
    ctx: egui::Context,
    code: SourceEditor,
    params: Vec<Parameter>,
    values: BTreeMap<String, Literal>,
    view: workbox_cad_ui::SolidView,
    pending: Option<Mesh>,
    pane: usize,
    ready: bool,
    error: String,
    measure: bool,
    original: String,
    compact: bool,
}
impl Editor {
    fn load(&mut self, source: String) {
        self.code.load(source);
        self.view = Default::default();
        self.view.set_fixed_frame(true);
        self.ready = false;
        self.pending = None;
        self.refresh();
        self.ctx.request_repaint();
    }
    fn refresh(&mut self) {
        self.values.clear();
        self.original = self.code.source().to_owned();
        let text = self.code.source();
        self.params = parameters(text, &parse(text, FileId(0)));
    }
    fn code(&mut self, ui: &mut Ui) {
        if self.code.show(ui) {
            self.refresh();
            edited(self.code.source());
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        theme::properties(ui);
        ui.heading("Parameters");
        if self.params.is_empty() {
            ui.weak("Add variables above the first module to customize this model.");
        }
        ScrollArea::vertical().show(ui, |ui| {
            if parameter_list(ui, &self.params, &mut self.values) {
                let mut text = self.original.clone();
                for p in self.params.iter().rev() {
                    if let Some(v) = self.values.get(&p.name) {
                        text.replace_range(
                            p.value_span.start as usize..p.value_span.end as usize,
                            &parameter_source(v),
                        );
                    }
                }
                self.code.update_source(text);
                edited(self.code.source());
            }
        });
    }
    fn viewport(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("Fit").clicked() {
                self.view.fit()
            }
            ui.toggle_value(&mut self.measure, "Measure");
        });
        if !self.error.is_empty() {
            ui.label(&self.error);
        }
        if self.ready {
            self.view.interact(ui, self.measure)
        } else {
            ui.centered_and_justified(|ui| ui.weak("3D view"));
        }
    }
}
impl eframe::App for Editor {
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some(mesh) = self.pending.take() {
            match self.view.replace_model(frame.wgpu_render_state().unwrap(), Arc::new(Geometry::Solid(mesh))) {
                Ok(()) => {
                    self.ready = true;
                    self.error.clear();
                }
                Err(e) => self.error = e.into(),
            }
        }
        let compact = ui.available_width() < 930.;
        if self.compact != compact {
            self.view.fit();
            self.compact = compact;
        }
        if compact {
            self.pane = theme::pane_tabs(ui, "panes", &["Code", "3D view", "Parameters"], self.pane);
            egui::CentralPanel::default().show(ui, |ui| match self.pane {
                0 => self.code(ui),
                1 => self.viewport(ui),
                _ => self.controls(ui),
            });
        } else {
            let w = ui.available_width();
            Panel::left("code")
                .default_size(w * 0.33)
                .size_range(270.0..=w * 0.46)
                .resizable(true)
                .show(ui, |ui| self.code(ui));
            Panel::right("params")
                .default_size(270.)
                .size_range(220.0..=w * 0.3)
                .resizable(true)
                .frame(theme::panel_frame(ui))
                .show(ui, |ui| self.controls(ui));
            egui::CentralPanel::default().show(ui, |ui| self.viewport(ui));
        }
    }
}

/// Resolve host values against parser spans, never concatenate raw SCAD expressions.
#[wasm_bindgen]
pub fn customize(mut text: String, json: &str) -> Result<String, JsValue> {
    let mut values: BTreeMap<String, serde_json::Value> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    for p in parameters(&text, &parse(&text, FileId(0))).into_iter().rev() {
        if let Some(v) = values.remove(&p.name) {
            let val = match p.default {
                Literal::Number(_) => v.as_f64().map(Literal::Number),
                Literal::Bool(_) => v.as_bool().map(Literal::Bool),
                Literal::String(_) => v.as_str().map(|s| Literal::String(s.into())),
                Literal::Vector(_) => serde_json::from_value(v).ok().map(Literal::Vector),
            }
            .ok_or_else(|| format!("Invalid value for {}", p.name))?;
            text.replace_range(p.value_span.start as usize..p.value_span.end as usize, &parameter_source(&val));
        }
    }
    if let Some(key) = values.keys().next() {
        return Err(format!("Unknown parameter: {key}").into());
    }
    Ok(text)
}
