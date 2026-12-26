use super::*;
use scad_engine::Call;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Navigation {
    pub initialized: bool,
    pub sidebar: bool,
    pub reference: bool,
    pub hidden: Vec<Vec<usize>>,
    query: String,
}
impl Navigation {
    pub(super) fn visible() -> Self {
        Self { sidebar: true, ..Default::default() }
    }
}
#[derive(Default)]
struct Tree {
    select: Option<Range<usize>>,
    toggle: Option<Vec<usize>>,
}
impl Tree {
    fn rows(&mut self, ui: &mut Ui, calls: &[Call], prefix: &[usize], hidden: &[Vec<usize>], depth: usize) {
        for call in calls {
            let mut nodes = prefix.to_vec();
            nodes.extend_from_slice(&call.nodes);
            let place = &call.place;
            let title = format!("{}({})", place.name, call.arguments);
            let mut row = |ui: &mut Ui| {
                let (icon, action) = if hidden.contains(&nodes) { (Icon::EyeOff, "Show") } else { (Icon::Eye, "Hide") };
                let width = (ui.available_width() - 32.).max(12.);
                let button = egui::Button::new(egui::RichText::new(&title).monospace().size(12.).color(
                    if ui.visuals().dark_mode {
                        egui::Color32::from_rgb(108, 199, 206)
                    } else {
                        egui::Color32::from_rgb(0, 97, 112)
                    },
                ))
                .frame(false)
                .truncate();
                if ui
                    .allocate_ui_with_layout(
                        egui::vec2(width, 22.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(width);
                            ui.add(button)
                        },
                    )
                    .inner
                    .on_hover_text(format!("{title}, line {}", place.line))
                    .clicked()
                {
                    self.select = Some(place.from..place.to);
                }
                if icon.tool(ui, &format!("{action} in the preview")).clicked() {
                    self.toggle = Some(nodes.clone());
                }
            };
            if call.children.is_empty() {
                ui.horizontal(row);
            } else {
                let id = ui.make_persistent_id(("call", &nodes));
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    depth < 4 && call.children.len() <= 12,
                )
                .show_header(ui, &mut row)
                .body(|ui| self.rows(ui, &call.children, &nodes, hidden, depth + 1));
            }
        }
    }
}
impl Workbench {
    pub(super) fn navigation(&mut self, ui: &mut Ui) {
        if !self.controls.nav.sidebar {
            return;
        }
        let active = self.workspace.current_mut();
        active.custom.refresh(active.editor.source());
        let mut symbol_range = None;
        let mut tree = Tree::default();
        let mut restore = false;
        egui::Panel::left("scad-files-outline")
            .default_size(212.)
            .frame(workbox_cad_ui::theme::panel_frame(ui))
            .size_range(120.0..=(ui.available_width() - 580.).clamp(120., 420.))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.spacing_mut().indent = 11.;
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.spacing_mut().interact_size.y = 20.;
                    ui.spacing_mut().button_padding.y = 2.;
                    self.file_list(ui);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Outline").strong().size(14.));
                        if !self.controls.nav.hidden.is_empty() {
                            restore = ui.small_button("Show all").clicked();
                        }
                    });
                    if let Some(model) = &self.current {
                        tree.rows(ui, &model.outline, &[], &self.controls.nav.hidden, 0);
                        if !model.complete_outline {
                            ui.small("Showing the first 3,000 calls.");
                        }
                    }
                    if !self.workspace.current().custom.symbols.is_empty() {
                        ui.separator();
                        workbox_cad_ui::theme::section(ui, "Modules and functions");
                        for symbol in &self.workspace.current().custom.symbols {
                            if ui
                                .selectable_label(
                                    false,
                                    egui::RichText::new(&symbol.name).monospace().color(if ui.visuals().dark_mode {
                                        egui::Color32::from_rgb(240, 163, 122)
                                    } else {
                                        egui::Color32::from_rgb(151, 63, 24)
                                    }),
                                )
                                .clicked()
                            {
                                symbol_range = Some(symbol.name_span.start as usize..symbol.name_span.end as usize);
                            }
                        }
                    }
                });
            });
        if let Some(range) = tree.select {
            self.workspace.active = self.workspace.main();
            self.workspace.current_mut().editor.select_bytes(range);
        } else if let Some(range) = symbol_range {
            self.workspace.current_mut().editor.select_bytes(range);
        }
        if restore {
            self.controls.nav.hidden.clear();
            self.schedule(Duration::ZERO);
        } else if let Some(path) = tree.toggle {
            let hidden = &mut self.controls.nav.hidden;
            if let Some(i) = hidden.iter().position(|v| v == &path) {
                hidden.remove(i);
            } else {
                hidden.push(path);
            }
            self.schedule(Duration::ZERO);
        }
    }
    pub(super) fn reference(&mut self, ui: &mut Ui) {
        if !self.controls.nav.reference {
            return;
        }
        let mut insert = None;
        let nav = &mut self.controls.nav;
        egui::Window::new("Language reference").open(&mut nav.reference).default_width(560.).show(ui.ctx(), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut nav.query)
                    .hint_text("Search the reference")
                    .desired_width(f32::INFINITY),
            );
            let query = nav.query.to_lowercase();
            let found: Vec<_> = scad_language::REFERENCE
                .iter()
                .filter(|e| {
                    let haystack = format!("{} {} {}", e.group, e.signature, e.description).to_lowercase();
                    query.split_whitespace().all(|q| haystack.contains(q))
                })
                .collect();
            egui::ScrollArea::vertical().max_height(370.).show(ui, |ui| {
                if found.is_empty() {
                    ui.label("Nothing found. Try another word.");
                }
                for group in found.chunk_by(|a, b| a.group == b.group) {
                    ui.heading(group[0].group);
                    for item in group {
                        egui::CollapsingHeader::new(format!("{}  ·  {}", item.name, item.description))
                            .id_salt((item.kind, item.name, found.len() < 4))
                            .default_open(found.len() < 4)
                            .show(ui, |ui| {
                                ui.monospace(item.signature);
                                for p in &item.parameters {
                                    if !p.description.is_empty() {
                                        ui.label(format!("{}  ·  {}", p.name, p.description));
                                    }
                                }
                                ui.monospace(item.example);
                                if ui.button("Insert").clicked() {
                                    insert = Some(item.example);
                                }
                            });
                    }
                }
            });
        });
        if let Some(example) = insert {
            nav.reference = false;
            let editor = &mut self.workspace.current_mut().editor;
            let start = editor.byte_offset();
            editor.source.insert_str(start, &format!("{example}\n"));
            let end = start + example.len() + 1;
            editor.select_bytes(end..end);
            self.edited();
        }
    }
}
