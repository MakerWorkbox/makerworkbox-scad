use super::*;
use crate::parameter::source;
mod presets;
use scad_engine::syntax::{
    FileId,
    customizer::{Literal, Parameter, parameters},
    parse,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Customizer {
    params: Vec<Parameter>,
    presets: presets::Menu,
    pub symbols: Vec<scad_language::OutlineItem>,
    values: BTreeMap<String, Literal>,
    parsed: bool,
}
impl Customizer {
    pub fn refresh(&mut self, text: &str) {
        if !self.parsed {
            let parsed = parse(text, FileId(0));
            self.symbols = scad_language::outline(&parsed)
                .into_iter()
                .filter(|item| item.kind != scad_language::Kind::Variable)
                .collect();
            self.params = parameters(text, &parsed);
            self.values.retain(|name, v| {
                self.params.iter().any(|p| {
                    &p.name == name
                        && std::mem::discriminant(&p.default) == std::mem::discriminant(v)
                        && p.default != *v
                })
            });
            self.parsed = true;
        }
    }
    pub(super) fn has_parameters(&self) -> bool {
        !self.params.is_empty()
    }
    pub(super) fn values(&self) -> &BTreeMap<String, Literal> {
        &self.values
    }
    pub fn invalidate(&mut self) {
        self.parsed = false;
    }
    #[cfg(test)]
    pub(super) fn set_test_width(&mut self, w: f64) {
        self.values.insert("width".into(), Literal::Number(w));
    }
    pub(super) fn shared_values(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (name, value) in &self.values {
            let json = match value {
                Literal::Number(v) => serde_json::Value::from(*v),
                Literal::String(v) => serde_json::Value::from(v.as_str()),
                Literal::Bool(v) => serde_json::Value::from(*v),
                Literal::Vector(v) => serde_json::json!(v),
            };
            map.insert(name.clone(), json);
        }
        serde_json::Value::Object(map)
    }
    pub fn overrides(&self) -> Vec<(String, String)> {
        self.values.iter().map(|(n, v)| (n.clone(), source(v))).collect()
    }
    fn commit(&mut self, text: &mut String) {
        for param in self.params.iter().rev() {
            if let Some(v) = self.values.get(&param.name) {
                let span = param.value_span;
                text.replace_range(span.start as usize..span.end as usize, &source(v));
            }
        }
        self.values.clear();
        self.invalidate();
    }
}

impl Workbench {
    /// Apply overrides to the preview without rewriting source. The host must first validate ranges, vector sizes and choices against the same document.
    pub fn preview_parameters(&mut self, values: &BTreeMap<String, Literal>) -> Result<(), String> {
        let doc = self.workspace.target_mut();
        doc.custom.refresh(doc.editor.source());
        for (name, value) in values {
            if !doc
                .custom
                .params
                .iter()
                .any(|p| p.name == *name && std::mem::discriminant(&p.default) == std::mem::discriminant(value))
            {
                return Err(format!("Check the parameter {name} in the current source."));
            }
        }
        doc.custom.values.clone_from(values);
        self.controls.nav.hidden.clear();
        self.schedule(Duration::ZERO);
        Ok(())
    }

    pub(super) fn customizer(&mut self, ui: &mut Ui) {
        self.parameter_panel(ui, false);
    }
    pub(super) fn parameter_panel(&mut self, ui: &mut Ui, full: bool) {
        if (!full && !self.controls.params) || !self.workspace.runnable() {
            return;
        }
        let doc = self.workspace.target_mut();
        let state = &mut doc.custom;
        state.refresh(doc.editor.source());
        let mut changed = false;
        let mut write = false;
        let body = |ui: &mut Ui| {
            workbox_cad_ui::theme::properties(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Parameters").strong().size(14.));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    changed |= state.presets.show(ui, doc.path.as_deref(), &state.params, &mut state.values);
                });
            });
            if !state.values.is_empty() {
                egui::Panel::bottom("parameter-actions").resizable(false).show(ui, |ui| {
                    ui.spacing_mut().button_padding.x = 5.;
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Reset all").clicked() {
                            state.values.clear();
                            changed = true;
                        }
                        write = ui.button("Write to file").clicked();
                    })
                });
            }
            if state.params.is_empty() {
                ui.label("No editable parameters.");
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                changed |= crate::parameter_list(ui, &state.params, &mut state.values);
            });
        };
        let frame = workbox_cad_ui::theme::panel_frame(ui);
        if full {
            egui::CentralPanel::default().frame(frame).show(ui, body);
        } else {
            egui::Panel::right("scad-parameters")
                .default_size(288.)
                .size_range(175.0..=(ui.available_width() * 0.36).max(175.))
                .frame(frame)
                .show(ui, body);
        }
        if write {
            self.controls.nav.hidden.clear();
            state.commit(&mut doc.editor.source);
            self.schedule(Duration::ZERO);
        } else if changed {
            self.controls.nav.hidden.clear();
            self.schedule(Duration::from_millis(120));
        }
    }
}

#[test]
fn write_parameter_spans_without_disturbing_unicode_or_comments() {
    let mut text = "// µ\nw = 5; // [1:10]\nv = [1,2];\ncube(w);".to_string();
    let mut c = Customizer::default();
    c.refresh(&text);
    c.values.insert("w".into(), Literal::Number(8.));
    c.values.insert("v".into(), Literal::Vector(vec![3., 4.]));
    assert_eq!(c.overrides().len(), 2);
    assert_eq!(c.shared_values(), serde_json::json!({"w":8.0,"v":[3.0,4.0]}));
    c.commit(&mut text);
    assert_eq!(text, "// µ\nw = 8; // [1:10]\nv = [3.0, 4.0];\ncube(w);");
    assert!(c.overrides().is_empty());
}

#[test]
fn first_edit_keeps_controls_in_place() {
    use egui_kittest::{Harness, kittest::Queryable};
    assert_eq!(crate::parameter::readable("insideWidth_2D"), "Inside width 2 d");
    let mut w = Workbench::new(egui::Context::default());
    w.controls.params = true;
    w.workspace.target_mut().editor.source = "width=2; // [1:20]\ninsideDepth=5; // [1:20]\ncube(width);".into();
    w.workspace.target_mut().custom.invalidate();
    let mut h = Harness::new_ui_state(|ui, w: &mut Workbench| w.customizer(ui), w);
    h.run();
    let before = h.query_all_by_label("Inside depth").find(|n| n.rect().width() > 80.).unwrap().rect();
    h.query_all_by_label("Width").find(|n| n.rect().width() > 80.).unwrap().click();
    h.run();
    assert_eq!(before, h.query_all_by_label("Inside depth").find(|n| n.rect().width() > 80.).unwrap().rect());
    h.get_by_label("Reset all").click();
    h.run();
    assert!(h.state_mut().workspace.target_mut().custom.overrides().is_empty());
}

#[test]
fn preview_handoff_does_not_edit_code() {
    let mut w = Workbench::new(egui::Context::default());
    let source = "width=2; cube(width);";
    w.set_source(source.into());
    let values = BTreeMap::from([("width".into(), Literal::Number(6.))]);
    w.preview_parameters(&values).unwrap();
    let model = w.current_model().unwrap();
    assert_eq!(model.values, &values);
    assert_eq!(model.buffers[&model.entry], source.as_bytes());
    assert!(w.preview_parameters(&BTreeMap::from([("width".into(), Literal::Bool(true))])).is_err());
    assert_eq!(w.current_model().unwrap().values, &values);
}
