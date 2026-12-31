use crate::{
    Desktop,
    baseplate::{self, Baseplate},
    preview::{Preview, Request},
    shell,
};
use eframe::egui::{self, Button, Ui};
use scad_engine::Geometry;
use std::sync::Arc;
use workbox_cad_ui::{
    SolidView,
    theme::{primary, toggle},
};

#[derive(Default)]
pub struct Plates {
    pub selected: Option<usize>,
    shown: Option<usize>,
    peel: bool,
    worker: Option<Preview>,
    requested: Option<(u64, Option<usize>, bool)>,
    generation: u64,
    pub mesh: Option<Arc<Geometry>>,
    view: SolidView,
    failure: Option<String>,
}
impl Plates {
    fn fits(&self, bed: [f64; 2], height: f64) -> bool {
        self.mesh.as_deref().is_some_and(|g| {
            let Geometry::Solid(m) = g else { return false };
            m.bounds().is_some_and(|b| {
                [bed[0], bed[1], height]
                    .into_iter()
                    .enumerate()
                    .all(|(i, limit)| b.max[i] - b.min[i] <= limit + 0.001)
            })
        })
    }
    pub fn new(single: bool) -> Self {
        Self {
            selected: single.then_some(1),
            ..Default::default()
        }
    }
}
use crate::shell::dimension;

/// Keep the model and linked drawer at the previous size until input completes.
/// A transient value such as the first digit must never unlink the two.
fn plate_dimension(ui: &mut Ui, label: &str, value: &mut f64) {
    let id = ui.scope_id().with(("plate-size", label));
    let mut draft = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(*value);
    let response = shell::field_response(ui, label, |ui| {
        ui.add_sized(
            [ui.available_width(), workbox_cad_ui::theme::ROW],
            egui::DragValue::new(&mut draft)
                .range(42.0..=2000.)
                .speed(0.1)
                .suffix(" mm")
                .update_while_editing(false),
        )
    });
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, draft));
    } else {
        ui.data_mut(|d| d.remove::<f64>(id));
        if response.changed() || response.drag_stopped() {
            *value = draft;
        }
    }
}

#[test]
fn typing_a_width_preserves_the_drawer_link() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = crate::project::History::default();
    let mut project = crate::project::Project::new_drawer_project();
    project
        .layout
        .tiles
        .push(crate::layout::Tile::new(8, 0, project.layout.new_bin(2, 1)));
    h.load(project);
    let mut app = Harness::builder()
        .with_context_setup(shell::fonts)
        .build_ui_state(
            |ui, h| {
                let mut plate = h.project().baseplate;
                plate_dimension(ui, "Width", &mut plate.size[0]);
                if h.project().baseplate != plate {
                    h.edit_plate(plate).unwrap();
                }
            },
            h,
        );
    app.run();
    app.get_by_role(egui::Role::SpinButton).click();
    app.run_steps(3);
    assert!(app.ctx.egui_wants_keyboard_input());
    for c in ["4", "6", "2"] {
        app.input_mut().events.push(egui::Event::Text(c.into()));
        app.run();
        assert_eq!(app.state().project().layout.width, 420.);
        assert!(app.state().project().plate_matches_drawer());
    }
    app.key_press(egui::Key::Enter);
    app.run();
    assert_eq!(app.state().project().layout.width, 462.);
    assert!(app.state().project().plate_matches_drawer());
    app.state_mut().undo();
    assert_eq!(app.state().project().layout.width, 420.);
}

impl Desktop {
    pub fn baseplate_ui(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let project = self.history.project();
        let mut plate = project.baseplate;
        let printer = project.printer.as_ref();
        let bed = baseplate::bed(printer);
        let layer = printer.map_or(0.2, |p| p.layer);
        let height = printer.map_or(325., |p| p.height);
        let mut plan = plate.plan(bed);
        let current = (
            self.history.revision(),
            self.plates.selected,
            self.plates.peel,
        );
        let mut use_layout = false;
        let mut queue = false;
        let mut export = None;
        crate::shell::tools(ui, self.mark.id(), crate::Tab::Baseplates, |ui| {
            self.planner.drawer_views(ui, self.history.project(), true);
            if ui.available_width() > 500. {
                ui.weak(format!("Bed · {} × {} mm", bed[0], bed[1]));
            }
            let count = plan.as_ref().map_or(0, Vec::len);
            let single = current.1.is_some() || count == 1;
            let ready = self.plates.requested == Some(current);
            let printable = ready && single && self.plates.fits(bed, height);
            let can_queue = if single {
                printable
            } else {
                ready && (1..=576).contains(&count)
            };
            crate::shell::output_tools(ui, |ui| {
                queue = ui
                    .add_enabled(can_queue, primary("Add to queue"))
                    .on_hover_text(if single {
                        "Add the selected segment"
                    } else {
                        "Add all segments"
                    })
                    .clicked();
                export = crate::shell::export_menu(ui, printable);
                self.printer_button(ui);
            });
        });
        let canvas = self.model_panel(ui, "baseplate-settings", |app, ui| {
            let project = app.history.project();
            let state = &mut app.plates;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.;

                    let drawer = &project.layout;
                    ui.strong(&project.cabinet.active);
                    if drawer.case.is_some() {
                        ui.small("HF organizers don't use Gridfinity baseplates. This plate is separate.");
                    } else if let Err(error) = drawer.check_plate_borders() {
                        ui.colored_label(ui.visuals().warn_fg_color,error);
                    } else if project.plate_matches_drawer() {
                        ui.small("Size, alignment and borders are shared with the drawer.");
                    } else {
                        ui.small(format!("Separate drawer · {} × {} mm",drawer.width,drawer.depth));
                        use_layout = ui.add_enabled(!app.planner.pending_edits(drawer), Button::new("Use drawer size"))
                            .on_hover_text("Copy the drawer size, alignment and borders to the plate.")
                            .on_disabled_hover_text("Apply your dimensions in Bins first.").clicked();
                    }
                    if project.printer.is_none() && !project.jobs.is_empty() {
                        ui.small(
                            "Adding a baseplate sets the whole queue to the H3C \
                             unless you select another printer.",
                        );
                    }

                    ui.horizontal(|ui| {
                        shell::section(ui, "Baseplate dimensions");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button("Reset")
                                .on_hover_text("Reset all baseplate settings")
                                .clicked()
                            {
                                plate = if project.plate_matches_drawer() {
                                    Baseplate::default().for_drawer(drawer)
                                } else {
                                    Baseplate::default()
                                };
                            }
                        });
                    });
                    plate_dimension(ui, "Width", &mut plate.size[0]);
                    plate_dimension(ui, "Depth", &mut plate.size[1]);
                    if shell::group(
                        ui,
                        "Solid borders (21 mm)",
                        format!("{} edges", plate.half_edges.iter().filter(|&&v| v).count()),
                        false,
                    ) {
                        ui.columns(4, |cols| {
                            for ((col, on), label) in cols
                                .iter_mut()
                                .zip(&mut plate.half_edges)
                                .zip(["Back", "Right", "Front", "Left"])
                            {
                                col.checkbox(on, label);
                            }
                        });
                    }
                    if shell::group(
                        ui,
                        "Grid alignment",
                        format!(
                            "{}% / {}%",
                            100. * plate.alignment[0],
                            100. * plate.alignment[1]
                        ),
                        false,
                    ) {
                        for (alignment, labels) in plate
                            .alignment
                            .iter_mut()
                            .zip([["Left", "Center", "Right"], ["Front", "Center", "Back"]])
                        {
                            ui.columns(3, |cols| {
                                for (i, (col, label)) in cols.iter_mut().zip(labels).enumerate() {
                                    let value = 0.5 * i as f64;
                                    if col
                                        .add_sized(
                                            [col.available_width(), 29.],
                                            shell::option_button(col, *alignment == value, label),
                                        )
                                        .clicked()
                                    {
                                        *alignment = value;
                                    }
                                }
                            });
                        }
                    }
                    if shell::group(
                        ui,
                        "Joints and edges",
                        if plate.joints {
                            "Puzzle joints"
                        } else {
                            "No joints"
                        },
                        false,
                    ) {
                        toggle(ui, "Puzzle joints", &mut plate.joints);
                        toggle(ui, "Separate borders", &mut plate.separate);
                        dimension(ui, "Corner radius", &mut plate.radius, 0., 20.);
                        dimension(ui, "Chamfer", &mut plate.chamfer, 0., 1.);
                    }
                    shell::section(ui, "Preview and export");
                    state.peel = shell::tab_strip(
                        ui,
                        ui.available_width(),
                        &["Body · 4 mm", &format!("Peel · {layer} mm")],
                        usize::from(state.peel),
                    ) == 1;
                    plan = plate.plan(bed);
                    if let Ok(parts) = &plan {
                        if state
                            .selected
                            .is_some_and(|id| !parts.iter().any(|p| p.id == id))
                        {
                            state.selected = None;
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut state.selected, None, "All");
                            for p in parts {
                                ui.selectable_value(
                                    &mut state.selected,
                                    Some(p.id),
                                    p.id.to_string(),
                                )
                                .on_hover_text(format!("{} × {} cells", p.cells[0], p.cells[1]));
                            }
                        });
                        if parts.len() > 1 && state.selected.is_none() {
                            ui.small("Queue all segments together or select one to export.");
                        }
                    }
                });
        });
        let before = &self.history.project().layout;
        let resize_drawer = !self.planner.pending_edits(before);
        let changes_layout = self.history.project().plate_matches_drawer() && resize_drawer;
        if use_layout {
            self.error = self.history.baseplate_from_layout().err();
        } else if plate != self.history.project().baseplate {
            self.error = if changes_layout {
                self.history.edit_plate(plate)
            } else {
                self.history.set_baseplate(plate)
            }
            .err();
        }
        if changes_layout && self.error.is_none() && !self.history.project().plate_matches_drawer()
        {
            self.error=Some("This plate doesn't fit the current layout. The drawer and its bins kept their sizes.".into());
        }
        let saved = self.history.project().baseplate;
        if saved != plate || self.history.revision() != current.0 {
            plate = saved;
            plan = plate.plan(bed);
            if changes_layout {
                self.planner.plate_resized();
            }
            if let Ok(parts) = &plan
                && self
                    .plates
                    .selected
                    .is_some_and(|id| !parts.iter().any(|part| part.id == id))
            {
                self.plates.selected = None;
            }
            queue = false;
            export = None;
            ui.ctx().request_repaint();
        }
        let state = &mut self.plates;
        let key = (self.history.revision(), state.selected, state.peel);
        let count = plan.as_ref().map_or(0, Vec::len);
        if state.requested != Some(key) {
            let worker = state
                .worker
                .get_or_insert_with(|| Preview::new(ui.ctx().clone()));
            state.generation += 1;
            worker.cancel(state.generation);
            state.mesh = None;
            state.requested = Some(key);
            state.failure = plan
                .and_then(|mut parts| {
                    if let Some(id) = state.selected {
                        parts.retain(|p| p.id == id);
                    }
                    if parts.len() > 128 {
                        return Err("Select one segment to preview this large drawer.".into());
                    }
                    worker.start(
                        state.generation,
                        Request::Baseplate(plate, parts, state.peel.then_some(layer)),
                    )
                })
                .err();
        }
        if let Some((result, _)) = state.worker.as_ref().and_then(|w| w.poll(state.generation)) {
            state.failure = result
                .and_then(|g| {
                    state.view.replace(
                        frame.wgpu_render_state().ok_or("GPU unavailable.")?,
                        g.clone(),
                    )?;
                    if state.shown != state.selected {
                        state.view.fit();
                    }
                    state.shown = state.selected;
                    state.mesh = Some(g);
                    Ok(())
                })
                .err();
        }
        let single = state.selected.is_some() || count == 1;
        let id = state.selected.unwrap_or(1);
        let part = if state.peel { "peel" } else { "body" };
        let fits = state.fits(bed, height);
        if current == key && queue {
            self.error = self
                .history
                .queue_baseplate(state.selected, state.peel)
                .err();
            if self.error.is_none() {
                crate::shell::navigation::queued(ui.ctx());
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if current == key
            && single
            && fits
            && let Some((ext, format)) = export
            && let Some(path) = rfd::FileDialog::new()
                .add_filter(ext, &[ext])
                .set_file_name(format!("GridClick-{id}-{part}.{ext}"))
                .save_file()
        {
            self.error = self.export(&path, format).err();
        }
        #[cfg(target_arch = "wasm32")]
        if current == key
            && single
            && fits
            && let Some((ext, format)) = export
            && let Some(mesh) = state.mesh.as_deref()
        {
            self.error =
                crate::download_mesh(&format!("GridClick-{id}-{part}.{ext}"), mesh, format).err();
        }
        canvas.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} × {} cells  ·  {count} segments",
                    plate.grid()[0],
                    plate.grid()[1]
                ));
            });
            if single && self.plates.mesh.is_some() && !fits {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Segment exceeds the usable build volume.",
                );
            }
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if let Some(e) = &self.plates.failure {
                ui.colored_label(ui.visuals().error_fg_color, e);
                if self.plates.view.has_model() {
                    ui.small("Previous preview");
                    self.editor.previous_view(ui, &mut self.plates.view);
                }
            } else {
                crate::shell::model_preview(
                    ui,
                    &mut self.editor,
                    &mut self.plates.view,
                    self.plates.mesh.is_some(),
                );
            }
        });
    }
}
