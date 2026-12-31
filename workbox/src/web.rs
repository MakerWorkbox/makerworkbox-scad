//! Browser host for Maker Workbox.
#![allow(dead_code)]
pub extern crate schemars;
extern crate self as rmcp;
mod baseplate;
mod baseplate_ui;
mod bin;
mod cases;
mod cuts;
mod hf;
#[path = "../../crates/workbox-scad-ui/src/native/icons.rs"]
mod icons;
#[path = "inspect/regions.rs"]
mod inspect;
mod labels;
mod layout;
mod layout_ui;
#[path = "web/preview.rs"]
mod preview;
mod printer;
mod project;
mod queue;
mod sbc;
mod shell;
mod sidebar;
#[path = "web/source.rs"]
mod source;
mod tools;
use eframe::egui;
use preview::{Preview, Request};
use shell::Tab;
use source::Source;
use std::sync::Arc;
use workbox_cad_ui::SolidView;
use workbox_cad_ui::theme;

use scad_engine::{Format, Geometry};
use wasm_bindgen::prelude::*;
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace=globalThis)]
    fn download(name: &str, bytes: &[u8]);
}
fn download_mesh(name: &str, model: &Geometry, format: Format) -> Result<(), String> {
    let Geometry::Solid(mesh) = model else {
        return Err("Select a 3D model.".into());
    };
    let bytes = scad_engine::write_mesh(mesh, format).ok_or("Could not export this mesh.")?;
    download(name, &bytes);
    Ok(())
}
impl Desktop {
    fn model_panel(
        &mut self,
        ui: &mut egui::Ui,
        id: &'static str,
        controls: impl FnOnce(&mut Desktop, &mut egui::Ui),
    ) -> shell::Canvas {
        shell::sidebar(ui, id, |ui| controls(self, ui))
    }
    fn printer_button(&self, ui: &mut egui::Ui) {
        let bed = queue::Bed::new(self.history.project().printer.as_ref());
        ui.label(format!("{} × {} mm", bed.width, bed.depth))
            .on_hover_text("Printer bed");
    }
}
struct HostEditor;
impl HostEditor {
    fn pick_model_view(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut SolidView,
    ) -> Option<workbox_cad_ui::SurfaceHit> {
        view.inspect(ui, false, true)
    }
    fn show_model_view(&mut self, ui: &mut egui::Ui, view: &mut SolidView) {
        view.interact(ui, false)
    }
    fn previous_view(&mut self, ui: &mut egui::Ui, view: &mut SolidView) {
        view.interact(ui, false)
    }
}
struct Desktop {
    tab: Tab,
    builder_tab: Tab,
    planner_tab: Tab,
    history: project::History,
    planner: layout_ui::Planner,
    plates: baseplate_ui::Plates,
    error: Option<String>,
    mark: egui::TextureHandle,
    editor: HostEditor,
    render: Preview,
    shown: Option<(Tab, u64, usize)>,
    requested: Option<(Tab, u64, usize)>,
    view: SolidView,
    mesh: Option<Arc<Geometry>>,
    archive: Vec<u8>,
    pages: usize,
    page: usize,
    label: usize,
    source: Source,
    measure: bool,
    status: String,
    selected_feature: Option<(inspect::Target, bool)>,
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace=globalThis)]
    fn chooseFile(folder: bool);
    #[wasm_bindgen(js_namespace=globalThis)]
    fn saveProject(data: &[u8], revision: u64);
    #[wasm_bindgen(js_namespace=globalThis)]
    fn unsaved(changed: bool);
}
#[wasm_bindgen]
pub struct Browser(eframe::WebRunner);
#[wasm_bindgen]
pub async fn start(
    canvas: web_sys::HtmlCanvasElement,
    route: String,
    dark: bool,
) -> Result<Browser, JsValue> {
    let runner = eframe::WebRunner::new();
    runner
        .start(
            canvas,
            eframe::WebOptions {
                depth_buffer: 32,
                ..Default::default()
            },
            Box::new(move |cc| {
                let ctx = &cc.egui_ctx;
                theme::install(ctx);
                ctx.set_theme(if dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                Ok(Box::new(Desktop::new(ctx, &route)))
            }),
        )
        .await?;
    Ok(Browser(runner))
}
#[wasm_bindgen]
impl Browser {
    pub fn saved(&self, revision: u64) {
        if let Some(mut app) = self.0.app_mut::<Desktop>()
            && app.history.revision() == revision
            && !app.source.dirty
        {
            app.history.mark_saved();
            app.render.wake();
        }
    }
    pub fn repaint(&self) {
        if let Some(app) = self.0.app_mut::<Desktop>() {
            app.render.wake();
        }
    }
    pub fn open(&self, name: String, data: Vec<u8>) -> Result<(), String> {
        let mut app = self
            .0
            .app_mut::<Desktop>()
            .ok_or("Workbox is still starting.")?;
        if name.to_lowercase().ends_with(".mwb") {
            let project = project::decode(&data)?;
            let ctx = app.render.context();
            *app = Desktop::new(&ctx, "bins");
            app.history.load(project);
            if let Some(m) = app.history.project().models.first() {
                let source = Source::restore(m);
                match source {
                    Ok(s) => {
                        app.source = s;
                        app.tab = Tab::Document
                    }
                    Err(e) => app.error = Some(e),
                }
            } else if !app.history.project().layout.tiles.is_empty()
                || app.history.project().layout.case.is_some()
            {
                app.tab = Tab::Layout;
            }
        } else {
            let files = if name.is_empty() {
                serde_json::from_slice(&data).map_err(|e| e.to_string())?
            } else {
                (
                    name.clone(),
                    std::collections::BTreeMap::from([(name, data)]),
                )
            };
            let source = Source::open(files.0, files.1)?;
            let mut source = source;
            source.request()?;
            // An import belongs to the project even after navigating away.
            source.dirty = true;
            app.render.cancel(0);
            app.source = source;
            app.tab = Tab::Scad;
            app.requested = None;
            app.shown = None;
            app.mesh = None;
        }
        app.render.wake();
        Ok(())
    }
}
impl Desktop {
    fn new(ctx: &egui::Context, route: &str) -> Self {
        let mut project = project::Project::new_drawer_project();
        let tab = match route {
            "storehouse" | "hf" => {
                project.bin = hf::Case::Medium.bin();
                project.layout = layout::Layout::for_case(hf::Case::Medium);
                Tab::Bins
            }
            "planner-hf" | "64811" | "64811-old" => {
                let case = match route {
                    "64811" => hf::Case::Small,
                    "64811-old" => hf::Case::SmallLegacy,
                    _ => hf::Case::Medium,
                };
                project.bin = case.bin_case().bin();
                project.layout = layout::Layout::case_preset(case);
                Tab::Layout
            }
            "planner" | "planner-gf" => Tab::Layout,
            "gridclick" | "baseplate" => Tab::Baseplates,
            "bins" | "builder" => Tab::Bins,
            "labels" => Tab::Labels,
            _ => Tab::Scad,
        };
        let mut history = project::History::default();
        history.load(project);
        let mut view = SolidView::default();
        view.set_fixed_frame(true);
        Self {
            tab,
            builder_tab: Tab::Bins,
            planner_tab: Tab::Layout,
            history,
            planner: Default::default(),
            plates: Default::default(),
            error: None,
            mark: shell::mark(ctx),
            editor: HostEditor,
            selected_feature: None,
            render: Preview::new(ctx.clone()),
            shown: None,
            requested: None,
            view,
            mesh: None,
            archive: vec![],
            pages: 0,
            page: 0,
            label: 0,
            source: Source::sample(),
            measure: false,
            status: String::new(),
        }
    }
    fn dirty(&self) -> bool {
        self.history.dirty() || self.source.dirty || self.planner.cell_history().is_some()
    }
    fn save(&mut self) -> Result<(), String> {
        if self.planner.cell_history().is_some() {
            return Err("Apply or cancel the cell edits before saving.".into());
        }
        if self.source.dirty
            || (self.source.model.is_none() && matches!(self.tab, Tab::Scad | Tab::Document))
        {
            self.source.record(&mut self.history)?;
        }
        saveProject(
            &project::encode(self.history.project())?,
            self.history.revision(),
        );
        Ok(())
    }
    fn undo(&mut self, redo: bool) {
        if self.planner.undo_cells(redo) {
            self.tab = Tab::Layout;
            return;
        }
        if self.source.dirty {
            self.error = Some("Save your SCAD edits before using project undo.".into());
            return;
        }
        if redo {
            self.history.redo()
        } else {
            self.history.undo()
        }
        if let Some(old) = self.source.model.as_ref() {
            if let Some(model) = self
                .history
                .project()
                .models
                .iter()
                .find(|m| m.id == old.id)
            {
                if model != old {
                    match Source::restore(model) {
                        Ok(s) => self.source = s,
                        Err(e) => self.error = Some(e),
                    }
                }
            } else {
                self.source = Source::sample();
                self.tab = Tab::Bins;
            }
        }
        self.requested = None;
        self.planner.clear_selection();
        self.plates = Default::default();
    }
    fn header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("workbox").show(ui, |ui| {
            icons::theme(ui);
            ui.horizontal_wrapped(|ui| {
                ui.image((self.mark.id(), egui::vec2(21., 21.)));
                ui.hyperlink_to("Maker Workbox", "https://makerworkbox.com/");
                ui.menu_button("File", |ui| {
                    if ui.button("Open project or SCAD file…").clicked() {
                        ui.close();
                        chooseFile(false);
                    }
                    if ui.button("Open SCAD folder…").clicked() {
                        ui.close();
                        chooseFile(true);
                    }
                    if ui.button("Save project…").clicked() {
                        ui.close();
                        self.error = self.save().err();
                    }
                    if ui.button("Save SCAD source…").clicked() {
                        ui.close();
                        download(&self.source.entry, self.source.code.source().as_bytes());
                    }
                    ui.hyperlink_to("Credits and licenses", "./licenses.txt");
                });
                let (undo, redo) = self
                    .planner
                    .cell_history()
                    .unwrap_or((self.history.can_undo(), self.history.can_redo()));
                if ui.add_enabled(undo, egui::Button::new("Undo")).clicked() {
                    self.undo(false);
                }
                if ui.add_enabled(redo, egui::Button::new("Redo")).clicked() {
                    self.undo(true);
                }
                if ui
                    .button(if ui.visuals().dark_mode {
                        "Light"
                    } else {
                        "Dark"
                    })
                    .clicked()
                {
                    ui.ctx().set_theme(if ui.visuals().dark_mode {
                        egui::Theme::Light
                    } else {
                        egui::Theme::Dark
                    });
                }
                if self.dirty() {
                    ui.weak("Unsaved changes");
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let group = match self.tab {
                    Tab::Scad => 0,
                    Tab::Layout | Tab::Baseplates => 2,
                    Tab::Queue => 3,
                    _ => 1,
                };
                let chosen = theme::tab_strip(
                    ui,
                    ui.available_width().min(350.),
                    &["SCAD", "Builder", "Planner", "Export"],
                    group,
                );
                if chosen != group {
                    self.status.clear();
                    self.tab = match chosen {
                        0 => Tab::Scad,
                        1 if self.tab == Tab::Scad => Tab::Document,
                        1 => self.builder_tab,
                        2 => self.planner_tab,
                        _ => Tab::Queue,
                    };
                    self.error = None;
                }
                if self.tab == Tab::Scad && ui.button("Build model").clicked() {
                    self.error = self.source.record(&mut self.history).err();
                    if self.error.is_none() {
                        self.tab = Tab::Document;
                    }
                }
                let n: u32 = self
                    .history
                    .project()
                    .jobs
                    .iter()
                    .map(|j| j.copies() as u32)
                    .sum();
                if n > 0 {
                    ui.label(format!("Queue · {n}"));
                }
                if !self.status.is_empty() {
                    ui.weak(&self.status);
                }
            });
        });
    }
    fn key(&self) -> (Tab, u64, usize) {
        match self.tab {
            Tab::Document | Tab::Scad => (Tab::Scad, self.source.revision, 0),
            Tab::Queue => (self.tab, self.history.revision(), self.page),
            Tab::Labels => (self.tab, self.history.revision(), self.label),
            _ => (self.tab, self.history.revision(), 0),
        }
    }
    fn request(&self) -> Result<Request, String> {
        let p = self.history.project();
        match self.tab {
            Tab::Bins => Ok(Request::Bin(self.history.bin())),
            Tab::Labels => Ok(Request::Label(
                p.labels
                    .get(self.label)
                    .cloned()
                    .unwrap_or_else(labels::Label::sample),
            )),
            Tab::Queue => Ok(Request::Queue(
                String::from_utf8(project::encode(p)?).map_err(|e| e.to_string())?,
                self.page,
            )),
            _ => self.source.request(),
        }
    }
    fn enqueue(&mut self) -> Result<(), String> {
        if self.tab == Tab::Bins {
            self.history.queue_bin()?;
        } else {
            let mut jobs = self.history.project().jobs.clone();
            let job = if self.tab == Tab::Labels {
                let label = self
                    .history
                    .project()
                    .labels
                    .get(self.label)
                    .cloned()
                    .unwrap_or_else(labels::Label::sample);
                queue::Job::Label {
                    label: Box::new(label),
                    copies: 1,
                }
            } else {
                self.source.record(&mut self.history)?;
                let mut part = queue::Snapshot::new(workbox_scad_ui::PrintPart {
                    name: self.source.entry.clone(),
                    source: 0,
                    version: 0,
                    geometry: self.mesh.clone().ok_or("Wait for the model.")?,
                })?;
                if let Some(m) = &self.source.model {
                    part.link(m);
                }
                queue::Job::Scad {
                    scad: part,
                    copies: 1,
                }
            };
            queue::Job::add(&mut jobs, job);
            self.history.set_jobs(jobs)?;
        }
        self.page = 0;
        self.status = "Added to queue".into();
        Ok(())
    }
    fn actions(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("model-actions").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if matches!(self.tab, Tab::Bins | Tab::Labels | Tab::Document) {
                    let tabs = [Tab::Document, Tab::Bins, Tab::Labels];
                    let index = tabs.iter().position(|&t| t == self.tab).unwrap();
                    let next = theme::tab_strip(ui, 222., &["Model", "Bins", "Labels"], index);
                    self.tab = tabs[next];
                }
                if self.tab == Tab::Bins {
                    self.bin_commands(ui);
                }
                if matches!(self.tab, Tab::Scad | Tab::Document) {
                    ui.strong(&self.source.entry);
                    if ui.button("Open…").clicked() {
                        chooseFile(false);
                    }
                }
                if self.tab == Tab::Queue {
                    if self.pages > 1 {
                        for i in 0..self.pages {
                            if ui
                                .selectable_label(self.page == i, format!("Plate {}", i + 1))
                                .clicked()
                            {
                                self.page = i;
                            }
                        }
                    }
                    self.printer_button(ui);
                }
                let current = self.shown == Some(self.key()) && self.mesh.is_some();
                // Flat SCAD uses display triangles only. A zero plate count
                // carries SVG data instead of a printable solid.
                if current && self.pages == 0 {
                    if ui.button("Download SVG").clicked() {
                        download("drawing.svg", &self.archive);
                    }
                    return;
                }
                if self.tab != Tab::Queue
                    && ui
                        .add_enabled(current, theme::primary("Add to queue"))
                        .clicked()
                {
                    self.error = self.enqueue().err();
                }
                if self.tab == Tab::Queue {
                    if ui
                        .add_enabled(
                            current && !self.archive.is_empty(),
                            theme::primary("Download 3MF"),
                        )
                        .clicked()
                    {
                        download("plates.3mf", &self.archive);
                    }
                } else if let Some((ext, format)) = shell::export_menu(ui, current)
                    && let Some(mesh) = &self.mesh
                {
                    self.error = download_mesh(&format!("model.{ext}"), mesh, format).err();
                }
            })
        });
    }
    fn controls(&mut self, ui: &mut egui::Ui) {
        match self.tab {
            Tab::Bins => self.properties(ui),
            Tab::Scad => {
                self.source.edit(ui);
            }
            Tab::Document => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Parameters");
                    if let Err(e) = self.source.controls(ui) {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    ui.separator();
                    if ui.button("Edit SCAD").clicked() {
                        self.tab = Tab::Scad;
                    }
                    if !self.history.project().models.is_empty() {
                        ui.strong("Project parts");
                        for model in &self.history.project().models {
                            if ui
                                .selectable_label(
                                    self.source.model.as_ref() == Some(model),
                                    &model.entry,
                                )
                                .clicked()
                            {
                                if self.source.dirty {
                                    self.error =
                                        Some("Save your edits before opening another part.".into());
                                } else {
                                    match Source::restore(model) {
                                        Ok(s) => {
                                            self.source = s;
                                            self.requested = None;
                                            self.shown = None;
                                            self.mesh = None;
                                        }
                                        Err(e) => self.error = Some(e),
                                    }
                                }
                            }
                        }
                    }
                });
            }
            Tab::Queue => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Print queue");
                    let mut jobs = self.history.project().jobs.clone();
                    let mut remove = None;
                    for (i, job) in jobs.iter_mut().enumerate() {
                        ui.label(match job {
                            queue::Job::Bin { bin, .. } => bin.size_label(),
                            queue::Job::Label { label, .. } => label.title().to_string(),
                            queue::Job::Case { part, .. } => format!("Case · {part:?}"),
                            queue::Job::GridClick { gridclick, .. } => gridclick.name(),
                            queue::Job::Scad { scad, .. } => scad.export_name(),
                        });
                        if let queue::Job::Scad { scad, .. } = job && let Some(link) = &scad.model {
                            let current = self.history.project().models.iter().find(|m| m.id == link.id);
                            let edited = self.source.dirty && self.source.model.as_ref().is_some_and(|m| m.id == link.id);
                            if edited || current.is_none_or(|model| model.revision() != link.revision) {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    "Earlier copy. Remove it and queue the edited part to update this plate.",
                                );
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(job.copies_mut()).range(1..=999).prefix("Copies "));
                            if ui.button("Remove").clicked() { remove = Some(i); }
                        });
                        ui.separator();
                    }
                    if let Some(i) = remove { jobs.remove(i); }
                    if jobs != self.history.project().jobs {
                        self.page = 0;
                        self.error = self.history.set_jobs(jobs).err();
                    }
                });
            }
            Tab::Labels => {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let p = self.history.project();
                    let mut list = p.labels.clone();
                    if ui.button("New label").clicked() {
                        self.label = list.len();
                        let mut sample = labels::Label::sample();
                        sample.id = uuid::Uuid::new_v4().to_string();
                        list.push(sample);
                    }
                    self.label = self.label.min(list.len().saturating_sub(1));
                    if list.len() > 1 {
                        for (i, label) in list.iter().enumerate() {
                            if ui
                                .selectable_label(i == self.label, label.title())
                                .clicked()
                            {
                                self.label = i;
                            }
                        }
                    }
                    let mut l = list
                        .get(self.label)
                        .cloned()
                        .unwrap_or_else(labels::Label::sample);
                    let before = l.clone();
                    labels::controls::edit(ui, &mut l);
                    if l != before {
                        if list.is_empty() {
                            list.push(l);
                        } else {
                            list[self.label] = l;
                        }
                    }
                    if list != p.labels {
                        self.error = self
                            .history
                            .set_labels(list, p.label_defaults.clone())
                            .err();
                    }
                });
            }
            _ => {}
        }
    }
    fn view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let key = self.key();
        if self.tab == Tab::Queue && self.history.project().jobs.is_empty() {
            self.page = 0;
            self.pages = 0;
            self.shown = None;
            self.archive.clear();
            ui.centered_and_justified(|ui| {
                ui.label("Add parts in Builder or Planner to prepare a print plate.")
            });
            return;
        }
        if self.requested != Some(key) {
            if self.requested.is_some_and(|k| k.0 != key.0) {
                self.mesh = None;
                self.view = SolidView::default();
                self.view.set_fixed_frame(true);
            }
            self.render.cancel(key.1);
            self.shown = None;
            self.requested = Some(key);
            self.archive.clear();
            self.error = self
                .request()
                .and_then(|r| self.render.start(key.1, r))
                .err();
        }
        if let Some((result, (pages, archive))) = self.render.poll(key.1) {
            self.error = result
                .and_then(|m| {
                    self.view.replace_model(
                        frame.wgpu_render_state().ok_or("WebGPU unavailable.")?,
                        m.clone(),
                    )?;
                    self.mesh = Some(m);
                    self.shown = Some(key);
                    self.pages = pages;
                    self.archive = archive;
                    Ok(())
                })
                .err();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Fit").clicked() {
                self.view.fit();
            }
            ui.toggle_value(&mut self.measure, "Measure");
            if self.shown != Some(key) {
                if self.error.is_none() {
                    ui.spinner();
                    ui.weak("Updating preview…");
                } else if self.mesh.is_some() {
                    ui.weak("Previous preview");
                }
            }
        });
        if let Some(mesh) = &self.mesh {
            if self.tab == Tab::Bins && self.shown == Some(key) && !self.measure {
                let mut bin = self.history.bin();
                if bin.tools.is_some() {
                    let (_, changed) = tools::gizmo::show(
                        ui,
                        &mut self.view,
                        &mut bin,
                        Default::default(),
                        key.1,
                        |u, v| v.inspect(u, false, false),
                    );
                    if changed {
                        self.error = self.history.edit(key.1, bin).err();
                    }
                } else if let Some(hit) = self.view.inspect(ui, false, true)
                    && let Geometry::Solid(m) = mesh.as_ref()
                    && let Some(regions) = inspect::Regions::new(&bin, m)
                {
                    self.selected_feature = Some((regions.at(hit.point), true));
                }
            } else {
                self.view
                    .interact(ui, self.measure && self.shown == Some(key));
            }
        }
    }
}
impl eframe::App for Desktop {
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(tab) = shell::switch(ui.ctx()) {
            self.tab = tab;
            self.error = None;
        }
        match self.tab {
            Tab::Document | Tab::Bins | Tab::Labels => self.builder_tab = self.tab,
            Tab::Layout | Tab::Baseplates => self.planner_tab = self.tab,
            _ => {}
        }
        self.header(ui);
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S)) {
            self.error = self.save().err();
        }
        if let Some(error) = self.error.clone() {
            egui::Panel::bottom("errors").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Dismiss").clicked() {
                        self.error = None;
                    }
                    ui.colored_label(ui.visuals().error_fg_color, error);
                })
            });
        }
        match self.tab {
            Tab::Layout => self.layout_ui(ui, frame),
            Tab::Baseplates => self.baseplate_ui(ui, frame),
            _ => {
                self.actions(ui);
                tools::set_revision(ui, self.history.revision());
                let id = match self.tab {
                    Tab::Scad => "source",
                    Tab::Queue => "queue-list",
                    Tab::Labels => "label-editor",
                    _ => "model-settings",
                };
                let canvas = if self.tab == Tab::Scad && ui.available_width() > 800. {
                    egui::Panel::left("web-source")
                        .default_size((ui.available_width() * 0.42).min(680.))
                        .size_range(300.0..=950.0)
                        .resizable(true)
                        .show(ui, |ui| self.controls(ui));
                    shell::Canvas(true)
                } else {
                    shell::sidebar(ui, id, |ui| self.controls(ui))
                };
                if let Some((target, true)) = self.selected_feature {
                    self.selected_feature = Some((target, false));
                }
                canvas.show(ui, |ui| self.view(ui, frame));
            }
        }
        unsaved(self.dirty());
    }
}
