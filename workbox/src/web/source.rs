use super::*;
use customizer_runtime::{Document, Overrides};
use project::models::Model;
use std::collections::BTreeMap;
use workbox_scad_ui::{SourceEditor, parameter_list};

const EXAMPLE: &str = "// Change the dimensions in Builder or edit this file.\nwidth = 60; // [20:1:200]\ndepth = 40; // [20:1:200]\nheight = 25; // [8:1:100]\nwall = 1.6; // [0.8:0.4:4]\n\ndifference() {\n    cube([width, depth, height]);\n    translate([wall, wall, wall])\n        cube([width-2*wall, depth-2*wall, height]);\n}\n";

#[derive(Default)]
pub(super) struct Source {
    pub code: SourceEditor,
    pub entry: String,
    pub values: Overrides,
    files: BTreeMap<String, Vec<u8>>,
    pub model: Option<Model>,
    pub revision: u64,
    pub dirty: bool,
}
impl Source {
    pub fn sample() -> Self {
        let mut s = Self {
            entry: "box.scad".into(),
            ..Default::default()
        };
        s.code.load(EXAMPLE.to_string());
        s
    }
    pub fn open(entry: String, mut files: BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let text = String::from_utf8(files.remove(&entry).ok_or("Select a SCAD file.")?)
            .map_err(|_| "Use UTF-8 for SCAD.")?;
        let mut s = Self {
            entry,
            files,
            ..Default::default()
        };
        s.code.load(text);
        Ok(s)
    }
    pub fn restore(m: &Model) -> Result<Self, String> {
        let (doc, values) = m.open()?;
        let mut s = Self::open(m.entry.clone(), doc.snapshot())?;
        s.model = Some(m.clone());
        s.values = values;
        Ok(s)
    }
    fn document(&self) -> Result<Document, String> {
        let mut files = self.files.clone();
        files.insert(self.entry.clone(), self.code.source().as_bytes().to_vec());
        Document::from_buffers(&self.entry, files, None)
    }
    pub fn request(&self) -> Result<Request, String> {
        let doc = self.document()?;
        let settings = doc.save(&self.values)?;
        Ok(Request::Source(doc.snapshot(), settings))
    }
    pub fn record(&mut self, history: &mut project::History) -> Result<(), String> {
        if !self.dirty && self.model.is_some() {
            return Ok(());
        }
        let doc = self.document()?;
        let mut m = Model::new(&doc, &self.values, None)?;
        if let Some(original) = &self.model {
            if original.matches(&doc) {
                m = original.with_values(&doc, &self.values)?;
                history.put_model(m.clone())?;
            } else {
                m.based_on = original
                    .origin
                    .clone()
                    .or_else(|| original.based_on.clone());
                m = history.replace_model(original, m)?;
            }
        } else {
            history.put_model(m.clone())?;
        }
        self.model = Some(m);
        self.dirty = false;
        Ok(())
    }
    pub fn edit(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.values.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Builder values override the defaults below.");
                if ui.button("Use file defaults").clicked() {
                    self.values.clear();
                    self.changed();
                }
            });
        }
        if self.code.show(ui) {
            self.changed();
            return true;
        }
        false
    }
    fn changed(&mut self) {
        self.revision += 1;
        self.dirty = true;
    }
    pub fn controls(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
        let doc = self.document()?;
        if doc.parameters().is_empty() {
            ui.label("This file has no adjustable parameters.");
        }
        if parameter_list(ui, doc.parameters(), &mut self.values) {
            self.changed();
        }
        Ok(())
    }
}
