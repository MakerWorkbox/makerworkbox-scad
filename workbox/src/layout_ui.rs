use crate::{
    Desktop, Tab,
    hf::Case,
    layout::{Layout, Region, Section, Tile},
    preview::{Preview, Request},
};
use eframe::egui::{
    self, Align2, Button, Color32, DragValue, FontId, Rect, Sense, Stroke, StrokeKind, Ui, vec2,
};
use workbox_cad_ui::{
    SolidView,
    theme::{accent, primary},
};

#[cfg(test)]
use crate::bin::Bin;
mod cabinet;
mod cells;
use cells::Cells;
mod gestures;
mod interior;
mod labels;
mod resize;
mod top_view;
mod views;
use views::{Mode, Split};
fn bin_system_hint(plan: &Layout, bin: &crate::bin::Bin) -> String {
    if let Some(case) = plan.case {
        if bin.shape.is_some() && bin.hf.is_some_and(|h| h.case != case) {
            return "This footprint belongs to another case. Choose Custom bin in Planner to draw one here.".into();
        }
        format!("Choose {} in Bins first.", case.bin_case().name())
    } else {
        "Choose Gridfinity in Bins first.".into()
    }
}

fn half_grid(ui: &mut Ui, plan: &mut Layout) -> bool {
    ui.label("Half grid");
    let mut changed = false;
    for (on, axis) in plan.half_grid.iter_mut().zip(["X", "Y"]) {
        let check = ui.checkbox(on, axis).on_hover_text(format!(
            "Use 21 mm steps along {axis}. Existing bins keep their size and position."
        ));
        ui.ctx()
            .accesskit_node_builder(check.id, |n| n.set_label(format!("Half grid {axis}")));
        changed |= check.changed();
    }
    changed
}

#[derive(Default)]
pub struct Planner {
    #[cfg(test)]
    pub(crate) board_rect: Option<Rect>,
    reserving: bool,
    label_batch: Option<labels::Batch>,
    cabinet: cabinet::Panel,
    interior: bool,
    confirm_replace: bool,
    selected: Option<usize>,
    reveal_editor: bool,
    drag: Option<gestures::Gesture>,
    gesture_revision: Option<u64>,
    draft: gestures::Draft,
    mode: Mode,
    split: Split,
    moving: bool,
    hf_pairs: bool,
    footprint: Option<Cells>,
    resize: Option<resize::Drag>,
    bin_panel: bool,
    placement_error: Option<String>,
    worker: Option<Preview>,
    requested: Option<u64>,
    view: SolidView,
    displayed: Option<u64>,
    failure: Option<String>,
    dimensions: Option<(f64, f64, u8)>,
}
impl Planner {
    pub fn with_split(mut self, split: bool) -> Self {
        if split {
            self.mode = Mode::Split;
        }
        self
    }
    pub fn new(preview: bool) -> Self {
        Self {
            mode: if preview { Mode::Model } else { Mode::Layout },
            ..Default::default()
        }
    }
    pub fn clear_selection(&mut self) {
        self.draft = Default::default();
        self.reserving = false;
        self.label_batch = None;
        self.footprint = None;
        self.cabinet = Default::default();
        self.selected = None;
        self.resize = None;
        self.bin_panel = false;
        self.reveal_editor = false;
        self.drag = None;
        self.moving = false;
        self.placement_error = None;
        self.dimensions = None;
    }
    pub(crate) fn pending_edits(&self, layout: &Layout) -> bool {
        self.footprint.is_some() || self.pending_size(layout)
    }

    pub fn pending_size(&self, layout: &Layout) -> bool {
        !self.interior
            && self
                .dimensions
                .is_some_and(|draft| draft != (layout.width, layout.depth, layout.height))
    }
    pub fn ready(&self) -> bool {
        self.mode == Mode::Layout || (self.displayed.is_some() && self.displayed == self.requested)
    }

    fn setup(
        &mut self,
        ui: &mut Ui,
        p: &mut Layout,
        project: &crate::project::Project,
    ) -> Result<(), String> {
        let current = &project.bin;
        if !self.interior {
            let mut system = p.case;
            let id = ui.label("Layout system").id;
            egui::ComboBox::from_id_salt("case-system")
                .width(ui.available_width())
                .selected_text(system.map_or("Gridfinity drawer", Case::name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut system, None, "Gridfinity drawer");
                    for c in [
                        Case::Small,
                        Case::SmallLegacy,
                        Case::Medium,
                        Case::Legacy,
                        Case::Large,
                    ] {
                        ui.selectable_value(&mut system, Some(c), c.name());
                    }
                })
                .response
                .labelled_by(id);
            if system != p.case {
                let factory = p
                    .case
                    .is_some_and(|case| case.is_small() && *p == Layout::case_preset(case));
                if (!p.tiles.is_empty() && !factory) || !p.reserved_cells.is_empty() {
                    return Err("Clear the bins and blocked cells before changing systems.".into());
                }
                *p = system.map_or_else(Layout::default, Layout::case_preset);
                self.clear_selection();
            }
        }
        if let Some(case) = p.case.filter(|c| c.is_small())
            && p.tiles.is_empty()
        {
            if ui.button("Load 15 bins").clicked() {
                *p = Layout::case_preset(case);
                self.clear_selection();
            }
        } else if !p.tiles.is_empty() && ui.button("Clear layout").clicked() {
            p.tiles.clear();
            if p.legacy_hf() {
                p.width = 10.;
                p.depth = 4.;
            }
            self.clear_selection();
        }
        if p.legacy_hf() {
            ui.label("This older layout extends beyond the 10 × 4 grid. Repack the bins to fit the case.");
            if ui.button("Repack into HF case").clicked() {
                *p = p.fit_hf()?;
                self.clear_selection();
            }
        } else if let Some(case) = p.case.filter(|c| c.is_small()) {
            ui.strong("3 × 6 grid");
            ui.small(format!(
                "Medium bins turned 90° · {} mm high",
                case.preset().height
            ));
            ui.small("Check the fit before printing the full set.");
        } else if p.case.is_some() {
            let [w, d] = p.area();
            ui.strong("10 × 4 main grid");
            ui.small(format!("{w:.1} × {d:.1} mm overall"));
            ui.small("The two 2 × 2 front sections rotate bins 90° beside the handle.");
        } else if !self.interior {
            let (w, d, h) = self.dimensions.get_or_insert((p.width, p.depth, p.height));
            crate::shell::section(ui, "Drawer dimensions");
            ui.columns(2, |col| {
                for (ui, (label, v, edges)) in col.iter_mut().zip([
                    ("Width (mm)", &mut *w, [1, 3]),
                    ("Depth (mm)", &mut *d, [0, 2]),
                ]) {
                    let id = ui.label(label).id;
                    ui.add_sized(
                        [ui.available_width(), 30.],
                        DragValue::new(v)
                            .range(
                                42.0..=1049.99
                                    + 21.
                                        * edges.into_iter().filter(|&i| p.half_edges[i]).count()
                                            as f64,
                            )
                            .speed(0.5),
                    )
                    .labelled_by(id);
                }
            });
            ui.horizontal(|ui| {
                let id = ui.label("New bins (U)").id;
                ui.add(DragValue::new(h).range(3..=20)).labelled_by(id);
                if ui.button("Apply size").clicked() {
                    p.width = *w;
                    p.depth = *d;
                    p.height = *h;
                }
            });
            crate::shell::section(ui, "Extra edge strips (21 mm)");
            ui.horizontal_wrapped(|ui| {
                for (on, label) in p
                    .half_edges
                    .iter_mut()
                    .zip(["Back", "Right", "Front", "Left"])
                {
                    ui.checkbox(on, label);
                }
            });
            if p.half_edges.contains(&true) {
                ui.small("Shaded edges are for drawers without a baseplate. GridClick borders are solid.");
            }
            let [cols, rows] = p.grid();
            let [usable_w, usable_d] = p.usable();
            let [dx, dy] = p.grid_steps();
            ui.small(format!(
                "{} × {} mm grid  ·  {:.2} × {:.2} mm left over",
                dx * 21,
                dy * 21,
                usable_w - f64::from(cols) * 42.,
                usable_d - f64::from(rows) * 42.
            ));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if self.reserving {
                        "Done blocking cells"
                    } else {
                        "Block cells"
                    })
                    .on_hover_text("Keep drawer hardware and other obstructions clear of bins")
                    .clicked()
                {
                    self.reserving = !self.reserving;
                    self.moving = false;
                    self.drag = None;
                    self.selected = None;
                    self.placement_error = None;
                    if self.reserving {
                        self.mode = Mode::Layout;
                        crate::shell::show_canvas(ui, "drawer-settings");
                    }
                }
                if !p.reserved_cells.is_empty() && ui.button("Clear blocked cells").clicked() {
                    p.reserved_cells.clear();
                    self.reserving = false;
                }
            });
            if !p.reserved_cells.is_empty() {
                ui.small(format!(
                    "{} blocked. Clear blocked cells to fit the grid to bins or use a baseplate or case.",
                    p.reserved_cells.len()
                ));
            }
            if !p.tiles.is_empty() && p.reserved_cells.is_empty() {
                let mut picked = None;
                ui.menu_button("Fit grid to bins", |ui| {
                    if (*w, *d, *h) != (p.width, p.depth, p.height) {
                        ui.label("Apply the size changes first.");
                        return;
                    }
                    let options = p.proposals();
                    if options.is_empty() {
                        ui.label("No arrangement fits within 12 × 12 cells.");
                    }
                    for (label, next) in options {
                        let [x, y] = next.grid();
                        if ui
                            .button(format!(
                                "{label}  ·  {x} × {y}  ·  {} × {} mm",
                                next.width, next.depth
                            ))
                            .clicked()
                        {
                            picked = Some(next);
                            ui.close();
                        }
                    }
                });
                if let Some(next) = picked {
                    *p = next;
                    self.dimensions = None;
                }
            }
        }
        ui.separator();
        crate::shell::section(ui, "Place a bin");
        if let Some(case) = p.case
            && !p.legacy_hf()
            && let Some(mask) = self.hf_picker(ui, case, None, p.blocked(None))
        {
            self.selected = Some(p.add(crate::hf::shape::tile(case, mask))?);
            self.moving = false;
        }
        if self.footprint.is_some() {
            self.moving = false;
            return Ok(());
        }
        ui.horizontal_wrapped(|ui| {
            if p.case.is_some_and(Case::offers_half_depth)
                && ui
                    .button("Add two half bins")
                    .on_hover_text("Fill one empty cell with two independent bins.")
                    .clicked()
            {
                self.selected = Some(p.add_hf_pair(Tile::new(0, 0, p.new_bin(1, 1)), None)?);
                self.moving = false;
            }
            let mut bin = p.new_bin(1, 1);
            bin.set_half_units(p.grid_steps());
            let [w, d] = bin.units();
            if ui.button(format!("Add {w} × {d}")).clicked() {
                self.selected = Some(p.add(Tile::new(0, 0, bin))?);
                self.moving = false;
            }
            let pair = p.case.is_some_and(Case::offers_half_depth)
                && current.shape.is_none()
                && current.half_units() == [2, 1];
            if ui
                .add_enabled(
                    p.accepts_bin(current),
                    Button::new(if pair {
                        "Add current pair".into()
                    } else if !current.rectangular() {
                        format!("Add current · {}", current.size_label())
                    } else {
                        format!(
                            "Add current {} × {}",
                            current.units()[0],
                            current.units()[1]
                        )
                    }),
                )
                .on_disabled_hover_text(bin_system_hint(p, current))
                .clicked()
            {
                let mut tile = Tile::new(0, 0, current.clone());
                tile.copy_artwork(project);
                self.selected = Some(if pair {
                    p.add_hf_pair(tile, None)?
                } else {
                    p.add(tile)?
                });
                self.moving = false;
            }
            Ok::<(), String>(())
        })
        .inner?;
        Ok(())
    }
    fn edit(&mut self, ui: &mut Ui, p: &mut Layout) -> Result<(), String> {
        let Some(i) = self.selected.filter(|i| *i < p.tiles.len()) else {
            ui.label("Select a bin to change its size or name.");
            return Ok(());
        };

        if !p.tiles[i].bin.rectangular() {
            crate::shell::section(ui, &p.tiles[i].bin.size_label());
            ui.text_edit_singleline(&mut p.tiles[i].name);
            if let (Some(case), Some(mask)) = (p.case, p.tiles[i].bin.shape) {
                if let Some(next) = self.hf_picker(ui, case, Some(mask), p.blocked(Some(i))) {
                    p.tiles[i].bin.shape = Some(next);
                }
            } else {
                workbox_cad_ui::theme::stepper(ui, "Height (U)", &mut p.tiles[i].bin.height, 20);
            }
            if self.footprint.is_none()
                && ui
                    .button(if self.moving { "Cancel move" } else { "Move" })
                    .clicked()
            {
                self.moving = !self.moving;
                crate::shell::show_canvas(ui, "drawer-settings");
            }
            if ui.button("Remove").clicked() {
                p.tiles.remove(i);
                self.clear_selection();
            }
            return Ok(());
        }
        let t = &mut p.tiles[i];
        crate::shell::section(ui, &format!("Bin {}  ·  {}", i + 1, t.bin.size_label()));
        let mut copy = false;
        let mut remove = false;
        ui.columns(2, |cols| {
            let action = |ui: &mut Ui, title: &str| {
                ui.add_sized([ui.available_width(), 30.], egui::Button::new(title))
                    .clicked()
            };
            if action(
                &mut cols[0],
                if self.moving { "Cancel move" } else { "Move" },
            ) {
                self.moving = !self.moving;
                self.placement_error = None;
            }
            let hf = t.bin.hf.is_some();
            if cols[1]
                .add_enabled_ui(!hf || !t.bin.half[1], |ui| {
                    action(ui, if hf { "Swap cell counts" } else { "Rotate" })
                })
                .inner
            {
                t.bin.rotate();
            }
            copy = action(&mut cols[0], "Duplicate");
            remove = action(&mut cols[1], "Remove");
        });
        let id = ui.label("Name").id;
        ui.add(
            egui::TextEdit::singleline(&mut t.name)
                .char_limit(60)
                .hint_text("Optional")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(id);
        ui.columns(if t.bin.hf.is_some() { 2 } else { 3 }, |cols| {
            if t.bin.hf.is_some() {
                crate::sidebar::hf_size(cols, &mut t.bin);
            } else {
                let mut span = t.bin.half_units();
                for (axis, label) in ["Width", "Depth"].into_iter().enumerate() {
                    if p.half_grid[axis] || span[axis] % 2 == 1 {
                        workbox_cad_ui::theme::scaled_stepper(
                            &mut cols[axis],
                            label,
                            &mut span[axis],
                            14,
                            2,
                        );
                    } else {
                        let mut units = span[axis] / 2;
                        workbox_cad_ui::theme::stepper(&mut cols[axis], label, &mut units, 7);
                        span[axis] = units * 2;
                    }
                }
                t.bin.set_half_units(span);
                workbox_cad_ui::theme::stepper(&mut cols[2], "Height (U)", &mut t.bin.height, 20);
            }
        });
        if p.case.is_some_and(Case::offers_half_depth)
            && t.span() == [2, 2]
            && !t.offset.contains(&true)
            && ui
                .button("Split into two half bins")
                .on_hover_text("Keep the name and labels on the first half.")
                .clicked()
        {
            return p.split_hf_cell(i, false);
        }
        if self.interior && !crate::sidebar::tool_editor(ui, &mut t.bin) {
            ui.columns(2, |cols| {
                workbox_cad_ui::theme::stepper(
                    &mut cols[0],
                    "Columns",
                    &mut t.bin.columns,
                    t.bin.width,
                );
                workbox_cad_ui::theme::stepper(&mut cols[1], "Rows", &mut t.bin.rows, t.bin.depth);
            });
            let mut snap = t.bin.finish.label == crate::bin::Label::Snap;
            if ui.checkbox(&mut snap, "Snap label holder").changed() {
                t.bin.finish.label = if snap {
                    crate::bin::Label::Snap
                } else {
                    crate::bin::Label::None
                };
            }
            if snap {
                crate::sidebar::grid_shelf(ui, &mut t.bin);
            } else if t.bin.finish.label == crate::bin::Label::None {
                if t.bin.finish.side.is_some() {
                    t.bin.finish.set_wall(crate::bin::Wall::Back);
                }
                t.bin.finish.per_slot = false;
                t.bin.finish.units = 1;
            }
        } else if !self.interior {
            if t.bin.hf.is_some() {
                crate::sidebar::hf_details(ui, &mut t.bin);
            } else {
                crate::sidebar::grid_details(ui, &mut t.bin);
                crate::sidebar::base_and_rim(ui, &mut t.bin);
            }
        }
        if remove || copy {
            self.moving = false;
        }
        if remove {
            p.tiles.remove(i);
            self.clear_selection();
        } else if copy {
            self.selected = Some(p.add(p.tiles[i].duplicate())?);
        }
        Ok(())
    }

    fn board(&mut self, ui: &mut Ui, p: &mut Layout) {
        let regions = p.regions();
        let [width, depth] = p.area();
        let space = ui.available_size();
        let scale = (space.x / width as f32)
            .min(space.y / depth as f32)
            .max(0.001);
        let (area, response) = ui.allocate_exact_size(space, Sense::click_and_drag());
        let board = Rect::from_center_size(area.center(), vec2(width as f32, depth as f32) * scale);
        #[cfg(test)]
        {
            self.board_rect = Some(board);
        }
        let point = |x: f64, y: f64| board.min + vec2(x as f32, y as f32) * scale;
        let pick = |pos: egui::Pos2| {
            let v = (pos - board.min) / scale;
            regions.iter().find_map(|r| {
                let [x, y] = r.pick([f64::from(v.x), f64::from(v.y)])?;
                Some((r.section, x, y))
            })
        };
        let tile_at =
            |p: &Layout, section, x, y| p.tiles.iter().position(|t| t.covers(section, x, y));
        let bounds = |t: &Tile| {
            let Some(r) = regions.iter().find(|r| r.section == t.section) else {
                return Rect::NOTHING;
            };
            let [x, y, w, d] = r.rect(t);
            Rect::from_min_max(point(x, y), point(x + w, y + d)).shrink(2.)
        };
        let ghosts = self.gestures(ui, &response, p, scale, &pick, &bounds);
        let paint = ui.painter_at(board);
        let stroke = ui.visuals().window_stroke;
        if p.case.is_none() {
            paint.rect_stroke(board, 0, stroke, StrokeKind::Inside);
            let [north, _, _, west] = p.half_edges;
            let region = regions[0];
            let [left, back] = region.origin;
            let mut y = back - if north { 21. } else { 0. };
            for (h, edge_y) in p.axis_spans(region, 1) {
                let mut x = left - if west { 21. } else { 0. };
                for (w, edge_x) in p.axis_spans(region, 0) {
                    if edge_x || edge_y {
                        paint.rect(
                            Rect::from_min_max(point(x, y), point(x + w, y + h)).shrink(1.),
                            3,
                            accent(ui).gamma_multiply(0.18),
                            stroke,
                            StrokeKind::Inside,
                        );
                    }
                    x += w;
                }
                y += h;
            }
        }
        let region_rect = |r: &Region, x: u8, y: u8| {
            Rect::from_min_size(
                point(
                    r.origin[0] + f64::from(x) * r.pitch[0],
                    r.origin[1] + f64::from(y) * r.pitch[1],
                ),
                vec2(r.pitch[0] as f32, r.pitch[1] as f32) * scale,
            )
        };
        for r in &regions {
            for y in 0..r.cells[1] {
                for x in 0..r.cells[0] {
                    let cell = region_rect(r, x, y);
                    let [dx, dy] = self.steps(p, r.section);
                    if p.reserved_cells.contains(&[x, y]) {
                        let ink = ui.visuals().warn_fg_color;
                        let rect = cell.shrink(1.);
                        paint.rect(
                            rect,
                            3,
                            ink.gamma_multiply(0.12),
                            Stroke::new(1., ink),
                            StrokeKind::Inside,
                        );
                        let inner = rect.shrink((rect.width() * 0.28).max(1.));
                        paint.line_segment([inner.left_top(), inner.right_bottom()], (1.5, ink));
                        paint.line_segment([inner.left_bottom(), inner.right_top()], (1.5, ink));
                        continue;
                    }
                    let step = cell.size() * vec2(f32::from(dx) / 2., f32::from(dy) / 2.);
                    for ix in 0..(2 / dx) {
                        for iy in 0..(2 / dy) {
                            let min = cell.min + step * vec2(f32::from(ix), f32::from(iy));
                            paint.rect(
                                Rect::from_min_size(min, step).shrink(1.),
                                3,
                                ui.visuals().faint_bg_color,
                                stroke,
                                StrokeKind::Inside,
                            );
                        }
                    }
                }
            }
        }
        if regions.len() == 3 || p.case.is_some_and(Case::is_small) {
            paint.text(
                point(width / 2., (depth + regions[0].size()[1]) / 2.),
                Align2::CENTER_CENTER,
                "Handle",
                FontId::proportional(14.),
                ui.visuals().weak_text_color(),
            );
        }
        let hovered =
            if self.footprint.is_none() && self.drag.is_none() && ui.rect_contains_pointer(board) {
                ui.input(|i| i.pointer.hover_pos())
                    .and_then(pick)
                    .and_then(|(section, x, y)| tile_at(p, section, x, y))
            } else {
                None
            };
        let mut remove = None;
        for (i, t) in p.tiles.iter().enumerate() {
            if !regions.iter().any(|r| r.section == t.section) {
                continue;
            }
            let r = bounds(t);
            let selected = self.selected == Some(i);
            let color = if selected {
                accent(ui)
            } else {
                let [r, g, b] = crate::layout::tile_color(i);
                Color32::from_rgb(r, g, b)
            };
            if self.footprint.is_some() && self.bin_panel && selected {
                continue;
            }
            let r = if !t.bin.rectangular()
                && let Ok(cells) = Cells::for_tile(t)
            {
                let rects = cells.rectangles(p);
                let tint = if selected || hovered == Some(i) {
                    0.65
                } else {
                    0.45
                };
                let mut patches = rects
                    .iter()
                    .map(|&[x, y, w, d]| Rect::from_min_max(point(x, y), point(x + w, y + d)))
                    .collect::<Vec<_>>();
                for fill in [ui.visuals().panel_fill, color.gamma_multiply(tint)] {
                    for &patch in &patches {
                        paint.rect_filled(patch, 0, fill);
                    }
                }
                for edge in Cells::outline(&rects) {
                    paint.line_segment(
                        edge.map(|[x, y]| point(x, y)),
                        Stroke::new(if selected { 2. } else { 1. }, color),
                    );
                }
                let Some(band) = top_view::shape_badge(ui, &paint, t, &mut patches) else {
                    continue;
                };
                band
            } else {
                top_view::draw(ui, &paint, t, r, color, selected);
                r
            };
            if !self.moving
                && !self.reserving
                && hovered == Some(i)
                && (!selected || r.width() >= 80. && r.height() >= 44.)
            {
                match top_view::actions(ui, r, i) {
                    Some(top_view::Action::Customize) => {
                        self.selected = Some(i);
                        self.reveal_editor = true;
                        ui.ctx().request_repaint();
                    }
                    Some(top_view::Action::Delete) => remove = Some(i),
                    None => {}
                }
            }
        }
        if let Some(cells) = &self.footprint {
            for [x, y, w, d] in cells.rectangles(p) {
                paint.rect_filled(
                    Rect::from_min_max(point(x, y), point(x + w, y + d)).shrink(1.),
                    3,
                    accent(ui).gamma_multiply(0.65),
                );
            }
        }
        if let Some(i) = remove {
            p.tiles.remove(i);
            self.selected = self.selected.and_then(|s| {
                if s == i {
                    None
                } else {
                    Some(s - usize::from(s > i))
                }
            });
        }
        if self.drag.is_none() {
            self.grips_2d(ui, p, &bounds);
        }
        for (t, valid) in ghosts {
            let color = if valid {
                accent(ui)
            } else {
                ui.visuals().error_fg_color
            };
            if !t.bin.rectangular()
                && let Ok(cells) = Cells::for_tile(&t)
            {
                for [x, y, w, d] in cells.rectangles(p) {
                    paint.rect(
                        Rect::from_min_max(point(x, y), point(x + w, y + d)).shrink(1.),
                        3,
                        color.gamma_multiply(0.4),
                        Stroke::new(2., color),
                        StrokeKind::Inside,
                    );
                }
                continue;
            }
            paint.rect(
                bounds(&t),
                6,
                color.gamma_multiply(0.4),
                Stroke::new(2., color),
                StrokeKind::Inside,
            );
        }
    }
}

impl Planner {
    pub(crate) fn drawer_views(
        &mut self,
        ui: &mut Ui,
        project: &crate::project::Project,
        plate: bool,
    ) {
        let hf = project.layout.case.is_some();
        let mut labels = vec![if hf { "HF bins" } else { "Bins" }];
        if !hf || plate {
            labels.push("Baseplate");
        }
        if project.interior.is_some() {
            labels.push("Case interior");
        }
        if labels.len() == 1 {
            ui.strong(project.layout.case.unwrap().name());
            return;
        }
        let current = if plate {
            1
        } else if self.interior {
            labels.len() - 1
        } else {
            0
        };
        let width = if labels.len() > 2 { 276. } else { 158. };
        let pending = self.pending_edits(&project.layout);
        let next = ui
            .add_enabled_ui(!pending, |ui| {
                crate::shell::tab_strip(ui, width, &labels, current)
            })
            .inner;
        if current != next {
            if next == 1 && !hf {
                crate::shell::navigate(ui.ctx(), Tab::Baseplates);
            } else {
                let interior = next != 0;
                if interior != self.interior {
                    *self = if interior {
                        Self::interior()
                    } else {
                        Self::default()
                    };
                }
                if plate {
                    crate::shell::navigate(ui.ctx(), Tab::Layout);
                }
                ui.ctx().request_repaint();
            }
        }
    }

    pub(crate) fn plate_resized(&mut self) {
        self.dimensions = None;
        self.drag = None;
        self.resize = None;
    }
}

impl Desktop {
    pub fn layout_ui(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        if self.history.project().interior.is_none() && self.planner.interior {
            self.planner = Planner::default();
        }
        crate::shell::tools(ui, self.mark.id(), crate::Tab::Layout, |ui| {
            self.planner.drawer_views(ui, self.history.project(), false);
            #[cfg(not(target_arch = "wasm32"))]
            if self.planner.interior && ui.button("Return to case").clicked() {
                self.case.reset();
                self.tab = Tab::Cases;
                ui.ctx().request_repaint();
            }
            let active = self.planner.plan(self.history.project());
            if ui
                .add_enabled(
                    self.planner.footprint.is_none() && !active.tiles.is_empty(),
                    Button::new("Labels…"),
                )
                .on_hover_text("Edit labels for every bin in this layout")
                .clicked()
            {
                self.planner.label_batch = Some(labels::Batch::new(
                    active,
                    self.history.project(),
                    None,
                    self.planner.interior,
                ));
            }
            crate::shell::output_tools(ui, |ui| {
                let p = self.history.project();
                if ui
                    .add_enabled(
                        self.planner.footprint.is_none() && !self.planner.plan(p).tiles.is_empty(),
                        primary("Add to queue"),
                    )
                    .on_hover_text("Add all bins in this layout to the print queue")
                    .on_disabled_hover_text(
                        "Finish editing cells and place at least one bin first.",
                    )
                    .clicked()
                {
                    self.error = self
                        .planner
                        .jobs(p)
                        .and_then(|jobs| self.history.set_jobs(jobs))
                        .err();
                    if self.error.is_none() {
                        crate::shell::navigation::queued(ui.ctx());
                        ui.ctx().request_repaint();
                    }
                }
                self.printer_button(ui);
            });
        });
        if self.planner.interior && self.history.project().interior.is_none() {
            self.planner = Planner::default();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let mut build = false;
        let mut plan = self.planner.plan(self.history.project()).clone();
        let current = self.history.bin();
        let planner = &mut self.planner;
        let rev = self.history.revision();
        if planner
            .gesture_revision
            .replace(rev)
            .is_some_and(|r| r != rev)
        {
            planner.drag = None;
            planner.track_cells(&plan);
        }
        let editing = planner.footprint.is_some();
        let canvas = crate::shell::sidebar(ui, "drawer-settings", |ui| {
            if editing {
                egui::ScrollArea::vertical().show(ui, |ui| planner.draft_panel(ui, &mut plan));
                return;
            }
            let pending = planner.pending_size(&plan);
            let switched = ui
                .add_enabled_ui(!pending, |ui| {
                    planner
                        .cabinet
                        .show(ui, &mut self.history, &mut plan, planner.interior)
                })
                .inner;
            if !switched && plan != *planner.plan(self.history.project()) {
                planner.clear_selection();
            }
            if switched {
                planner.clear_selection();
                planner.interior = false;
                planner.confirm_replace = false;
                plan = self.history.project().layout.clone();
                self.plates = Default::default();
                #[cfg(not(target_arch = "wasm32"))]
                self.case.reset();
                self.error = None;
                ui.ctx().request_repaint();
            }
            if std::mem::take(&mut planner.reveal_editor) {
                planner.bin_panel = true;
            }

            let label = if planner.interior {
                "Interior"
            } else {
                "Layout"
            };
            let previous_panel = planner.bin_panel;
            planner.bin_panel = crate::shell::tab_strip(
                ui,
                ui.available_width(),
                &[label, "Selected bin"],
                usize::from(planner.bin_panel),
            ) == 1;
            if previous_panel != planner.bin_panel {
                planner.reserving = false;
            }
            egui::ScrollArea::vertical()
                .id_salt(planner.bin_panel)
                .show(ui, |ui| {
                    if !planner.bin_panel {
                        if !planner.interior && plan.case.is_none() {
                            let project = self.history.project();
                            if project.plate_matches_drawer() && plan.check_plate_borders().is_ok() {
                                ui.small("Size, alignment and borders are shared with the baseplate.");
                            } else if !project.plate_matches_drawer() {
                                let [w, d] = project.baseplate.size;
                                ui.small(format!("Separate baseplate · {w} × {d} mm"));
                                if ui.add_enabled(!pending, Button::new("Use baseplate size"))
                                    .on_hover_text("Copy the size, alignment and borders to this drawer. Keep the bins.")
                                    .clicked() {
                                    self.error = self.history.layout_from_baseplate().err();
                                    if self.error.is_none() {
                                        planner.plate_resized();
                                        plan = self.history.project().layout.clone();
                                        ui.ctx().request_repaint();
                                    }
                                }
                            }
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        match planner.case_actions(ui, self.history.project(), &mut plan) {
                            Ok(clicked) => build = clicked,
                            Err(e) => self.error = Some(e),
                        }
                        let selected = planner.selected;
                        if let Err(e) = planner.setup(ui, &mut plan, self.history.project()) {
                            self.error = Some(e);
                        }
                        if selected != planner.selected && planner.selected.is_some() {
                            planner.reveal_editor = true;
                            ui.ctx().request_repaint();
                        }
                        return;
                    }
                    if let Some(i) = planner.selected.filter(|i| *i < plan.tiles.len())
                        && ui.button("Edit bin labels…").clicked()
                    {
                        planner.label_batch = Some(labels::Batch::new(
                            &plan,
                            self.history.project(),
                            Some(i),
                            planner.interior,
                        ));
                    }
                    let key = (
                        "planner-bin",
                        planner.interior,
                        planner.selected,
                        planner
                            .selected
                            .and_then(|i| plan.tiles.get(i))
                            .map(|t| t.start()),
                    );
                    if let Err(e) = ui.push_id(key, |ui| planner.edit(ui, &mut plan)).inner {
                        self.error = Some(e);
                    }
                    if let Some(i) = planner.selected.filter(|i| *i < plan.tiles.len()) {
                        if ui
                            .add_sized(
                                [ui.available_width(), 30.],
                                egui::Button::new("Copy to bin designer"),
                            )
                            .clicked()
                        {
                            self.error = self.history.copy_placement(&plan.tiles[i]).err();
                            if self.error.is_none() {
                                self.tab = Tab::Bins;
                                ui.ctx().request_repaint();
                            }
                        }
                        if ui
                            .add_enabled(
                                plan.accepts_bin(&current),
                                Button::new("Replace with current bin")
                                    .min_size(egui::vec2(ui.available_width(), 30.)),
                            )
                            .on_disabled_hover_text(bin_system_hint(&plan, &current))
                            .clicked()
                        {
                            if current.shape.is_some() {
                                plan.tiles[i].section = plan.case.map_or(Section::Main, Case::main_section);
                                plan.tiles[i].set_start([1, 1]);
                            }
                            planner.footprint = None;
                            plan.tiles[i].bin = current;
                            plan.tiles[i].copy_artwork(self.history.project());
                        }
                    }
                });
        });
        if !editing && planner.footprint.is_some() {
            planner.start_cells(ui);
        }
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.ctx().memory(|m| m.top_modal_layer().is_none())
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            planner.moving = false;
            planner.cancel_cells();
        }
        canvas.show(ui, |ui| {
            let [cols, rows] = plan.grid();
            ui.horizontal_wrapped(|ui| {
                let modes = [Mode::Model, Mode::Split, Mode::Layout];
                planner.mode = modes[crate::shell::tab_strip(
                    ui,
                    204.,
                    &["3D", "Split", "Layout"],
                    modes.iter().position(|&m| m == planner.mode).unwrap(),
                )];
                if plan.case.is_none() {
                    if half_grid(ui, &mut plan) {
                        planner.placement_error = None;
                    }
                } else if plan.case.is_some_and(Case::offers_half_depth) {
                    ui.checkbox(&mut planner.hf_pairs, "Half bins")
                        .on_hover_text("Click an empty cell to place two half bins. Move and resize in half-depth steps.");
                }
                if !plan.legacy_hf() {
                    planner.cell_toolbar(ui,&mut plan);
                }
                if ui.available_width() >= 310. {
                    if plan.legacy_hf() {
                        ui.strong(format!("Legacy grid · {cols} × {rows}"));
                    } else if plan.case.is_some_and(|case| !case.is_small()) {
                        ui.strong("10 × 4 + two 2 × 2 sections");
                    } else {
                        let r = plan.regions()[0];
                        let [x, y] = [0, 1].map(|axis| plan.axis_spans(r, axis).count());
                        ui.strong(format!("{x} × {y} grid"));
                    }
                }
                let [dx, dy] = plan.grid_steps();
                let scale = 4. / f64::from(dx * dy);
                ui.label(format!(
                    "{} {}  ·  {} of {} cells",
                    plan.tiles.len(),
                    if plan.tiles.len() == 1 { "bin" } else { "bins" },
                    plan.used_cells() * scale,
                    plan.capacity() * scale
                ));
            });
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if let Some(e) = &planner.placement_error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            if planner.mode != Mode::Layout || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                planner.reserving = false;
            }
            ui.small(if planner.footprint.is_some() {
                "Drag from an empty cell to add cells or from a selected cell to erase. Esc cancels."
            } else if planner.reserving {
                "Select empty cells to block or unblock them. Press Esc when done."
            } else if planner.moving {
                "Click the new back-left cell of the bin. Press Esc to cancel."
            } else if planner.resize.is_some() {
                "Release to resize. Press Esc to cancel."
            } else if planner.selected.and_then(|i|plan.tiles.get(i)).is_some_and(|t|!t.bin.rectangular()) {
                "Choose Edit cells to change the shape. Drag an occupied cell in Layout to move the bin."
            } else if planner.hf_pairs && plan.case.is_some_and(Case::offers_half_depth) {
                "Click an empty cell to place two half bins. Select either bin to edit it."
            } else if !plan.reserved_cells.is_empty() {
                "Crossed cells are blocked. Use Block cells in Layout to change them."
            } else if planner.mode == Mode::Layout {
                "Drag empty cells to draw. Drag a bin to move or swap. Select it and drag a dot to resize."
            } else if planner.selected.is_some() {
                "Drag a round handle to resize. Drag the background to orbit."
            } else {
                "Click a bin to edit or an empty cell to add. Drag to orbit."
            });
            let (board, model) = planner.split.panes(ui, planner.mode);
            if let Some(rect) = board {
                let mut pane = views::pane(ui, "layout", rect);
                planner.board(&mut pane, &mut plan);
            }
            if model.is_none() {
                planner.resize = None;
            }
            if let Some(rect) = model {
                let mut ui = views::pane(ui, "model", rect);
                let project = self.history.project();
                let rev = self.history.revision();
                planner.refresh(&ui, frame, project, rev);
                if let Some(e) = &planner.failure {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                    if planner.displayed.is_some() {
                        ui.small("Previous preview");
                        self.editor.previous_view(&mut ui, &mut planner.view);
                    }
                } else if planner.displayed.is_some() {
                    let current_geometry =
                        planner.displayed == Some(rev) && planner.plan(project) == &plan;
                    let pocket = planner.selected.filter(|&i| {
                        current_geometry
                            && !planner.moving
                            && planner.footprint.is_none()
                            && planner.resize.is_none()
                            && plan.tiles.get(i).is_some_and(|t| t.bin.tools.is_some())
                    });
                    let hit = if let Some(i) = pocket {
                        let tile = &plan.tiles[i];
                        let region = plan
                            .regions()
                            .into_iter()
                            .find(|r| r.section == tile.section)
                            .expect("validated region");
                        let [x, y, w, h] = region.rect(tile);
                        let [width, depth] = plan.area();
                        let base = if planner.interior {
                            project.rugged.as_ref().map_or(0., |c| c.bin_origin_z())
                        } else {
                            0.
                        };
                        let place = crate::tools::gizmo::Placement {
                            center: [x + w / 2. - width / 2., depth / 2. - y - h / 2., base],
                            turned: tile.section != crate::layout::Section::Main,
                        };
                        crate::tools::gizmo::show(
                            &mut ui,
                            &mut planner.view,
                            &mut plan.tiles[i].bin,
                            place,
                            rev,
                            |u, v| self.editor.pick_model_view(u, v),
                        )
                        .0
                    } else {
                        self.editor.pick_model_view(&mut ui, &mut planner.view)
                    };
                    if !current_geometry {
                        ui.painter().text(
                            ui.max_rect().left_top(),
                            Align2::LEFT_TOP,
                            "Updating 3D preview…",
                            FontId::proportional(12.),
                            ui.visuals().text_color(),
                        );
                    }
                    if current_geometry {
                        planner.highlight(&ui, project);
                        if planner.footprint.is_none(){planner.handles(&ui, project, &mut plan, rev);}
                    }
                    if let Some(hit) = hit
                        && current_geometry
                    {
                        planner.resize = None;
                        planner.placement_error = planner.pick_cell(&mut plan, hit.point).err();
                        ui.ctx().request_repaint();
                    }
                } else {
                    ui.spinner();
                    ui.label("Building layout…");
                }
            }
        });
        planner.track_cells(&plan);
        if let Some(batch) = &mut planner.label_batch
            && batch.show(ui.ctx(), &mut plan)
        {
            planner.label_batch = None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if build {
            self.error = self.history.build_case().err();
            if self.error.is_none() {
                self.case.reset();
                self.tab = Tab::Cases;
                ui.ctx().request_repaint();
            }
        }
        #[cfg(target_arch = "wasm32")]
        let build = false;
        if !build && plan != *planner.plan(self.history.project()) {
            self.error = if planner.interior {
                self.history.set_interior(plan)
            } else {
                self.history.edit_drawer(plan)
            }
            .err();
            if self.error.is_some() {
                planner.dimensions = None;
            }
            ui.ctx().request_repaint();
        }
    }
}

#[test]
fn click_across_rotated_sections() {
    let mut p = Layout::for_case(Case::Large);
    let mut planner = Planner {
        footprint: Some(Cells::default()),
        ..Default::default()
    };
    for (section, x, y) in [
        (Section::Left, 1, 1),
        (Section::Left, 3, 1),
        (Section::Left, 1, 3),
        (Section::Left, 3, 3),
        (Section::Main, 1, 7),
        (Section::Main, 3, 7),
        (Section::Main, 5, 7),
    ] {
        planner.choose(&mut p, section, x, y).unwrap();
    }
    let mask = planner.footprint.as_ref().unwrap().hf;
    assert_eq!(mask, (15u64 << 40) | (7 << 30));
    p.add(crate::hf::shape::tile(Case::Large, mask)).unwrap();
    assert!(planner.choose(&mut p, Section::Left, 2, 2).is_err());
    planner.footprint = None;
    planner.choose(&mut p, Section::Left, 2, 2).unwrap();
    assert_eq!(planner.selected, Some(0));
}

#[test]
fn draw_seven_cells_in_planner() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_context_setup(crate::shell::fonts)
        .with_size(vec2(360., 1200.))
        .build_ui_state(
            |ui, (planner, p)| {
                planner
                    .setup(ui, p, &crate::project::Project::default())
                    .unwrap()
            },
            (Planner::default(), Layout::for_case(Case::Medium)),
        );
    h.run();
    h.get_by_label("Draw custom bin").click();
    h.run();
    for name in [
        "Front left · 1 × 1",
        "Front left · 2 × 1",
        "Front left · 1 × 2",
        "Front left · 2 × 2",
        "Main · 1 × 4",
        "Main · 2 × 4",
        "Main · 3 × 4",
        "Main · 4 × 4",
        "Main · 4 × 4",
    ] {
        h.get_by_label(name).click();
        h.run();
    }
    h.get_by_label("Create bin").click();
    h.run();
    assert_eq!(h.state().1.blocked(None), (15u64 << 40) | (7 << 30));
}

#[test]
fn half_grid_changes_placement_per_axis_and_leaves_existing_bins_alone() {
    use egui_kittest::{Harness, kittest::Queryable};
    for (axes, span, count) in [
        ([true, false], [1, 2], 2),
        ([false, true], [2, 1], 2),
        ([true, true], [1, 1], 4),
    ] {
        let plan = Layout {
            width: 42.,
            depth: 42.,
            ..Default::default()
        };
        let mut h = Harness::builder()
            .with_context_setup(crate::shell::fonts)
            .with_size(vec2(360., 1200.))
            .build_ui_state(
                |ui, (planner, p)| {
                    ui.horizontal(|ui| half_grid(ui, p));
                    planner
                        .setup(ui, p, &crate::project::Project::default())
                        .unwrap();
                },
                (Planner::default(), plan),
            );
        h.run();
        for (selected, label) in axes.into_iter().zip(["Half grid X", "Half grid Y"]) {
            if selected {
                h.get_by_label(label).click();
                h.run();
            }
        }
        let [w, d] = span.map(|n| f32::from(n) / 2.);
        for i in 0..count {
            h.get_by_label(&format!("Add {w} × {d}")).click();
            h.run();
            assert_eq!(h.state().1.tiles[i].bin.half_units(), span);
        }
        let before = h.state().1.tiles.clone();
        let p = &mut h.state_mut().1;
        assert_eq!(p.half_grid, axes);
        p.validate().unwrap();
        assert_eq!(p.used_cells(), 1.);
        assert_eq!(p.jobs(&[]).unwrap()[0].bin().unwrap().half_units(), span);
        p.half_grid = [false; 2];
        p.validate().unwrap();
        assert_eq!(before, p.tiles);
    }
}

#[test]
fn half_grid_respects_each_edge_and_round_trips_in_a_stored_drawer() {
    use crate::project::{self, cabinet::Action};
    let mut plan = Layout {
        width: 105.,
        depth: 105.,
        half_edges: [true, false, false, true],
        half_grid: [true, false],
        ..Default::default()
    };
    let mut planner = Planner::default();
    let region = plan.regions()[0];
    assert_eq!(plan.axis_spans(region, 0).count(), 5);
    assert_eq!(plan.axis_spans(region, 1).count(), 3);
    assert_eq!(planner.snap(&plan, Section::Main, 0, 2), Some([0, 1]));
    assert_eq!(planner.snap(&plan, Section::Main, 2, 0), None);
    planner.choose(&mut plan, Section::Main, 0, 2).unwrap();
    assert_eq!(plan.regions()[0].rect(&plan.tiles[0]), [0., 21., 21., 42.]);
    plan.half_grid = [false, true];
    planner.choose(&mut plan, Section::Main, 2, 0).unwrap();
    assert_eq!(plan.regions()[0].rect(&plan.tiles[1]), [21., 0., 42., 21.]);
    let mut h = project::History::default();
    h.set_layout(plan.clone()).unwrap();
    h.drawer(Action::Duplicate, "Duplicate").unwrap();
    assert_eq!(h.project().layout, plan);
    h.undo();
    h.drawer(Action::New, "Other").unwrap();
    assert_eq!(h.project().layout.half_grid, [false; 2]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("half-grid.mwb");
    project::save(&path, h.project()).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(data["version"], 26);
    h.load(project::open(&path).unwrap());
    h.drawer(Action::Switch, "Drawer 1").unwrap();
    assert_eq!(h.project().layout, plan);
}

#[test]
fn small_storehouse_switch_reset_and_protect_edited_bins() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_context_setup(crate::shell::fonts)
        .with_size(vec2(360., 1000.))
        .build_ui_state(
            |ui, (planner, p, error)| {
                if let Err(e) = planner.setup(ui, p, &crate::project::Project::default()) {
                    *error = Some(e);
                }
            },
            (Planner::default(), Layout::case_preset(Case::Small), None),
        );
    h.run();
    h.get_by_role_and_label(egui::Role::ComboBox, "Layout system")
        .click();
    h.run();
    h.get_by_label(Case::SmallLegacy.name()).click();
    h.run();
    let mut expected = Layout::case_preset(Case::SmallLegacy);
    assert_eq!(h.state().1, expected);
    h.get_by_label("Clear layout").click();
    h.run();
    assert_eq!(h.state().1, Layout::for_case(Case::SmallLegacy));
    h.get_by_label("Load 15 bins").click();
    h.run();
    assert_eq!(h.state().1, expected);
    assert!(h.state().2.is_none());
    expected.tiles[0].name = "Bolts".into();
    h.state_mut().1 = expected.clone();
    h.get_by_role_and_label(egui::Role::ComboBox, "Layout system")
        .click();
    h.run();
    h.get_by_label(Case::Medium.name()).click();
    h.run();
    assert!(h.state().2.is_some());
    assert_eq!(h.state().1, expected);
}

#[test]
fn hf_planner_size_actions() {
    use egui_kittest::{Harness, kittest::Queryable};
    for case in [Case::Medium, Case::Legacy, Case::Large] {
        let mut h = Harness::builder()
            .with_context_setup(crate::shell::fonts)
            .with_size(vec2(360., 1200.))
            .build_ui_state(
                |ui, (planner, p)| {
                    if planner.selected.is_some() {
                        planner.edit(ui, p).unwrap();
                    } else {
                        planner
                            .setup(ui, p, &crate::project::Project::default())
                            .unwrap();
                    }
                },
                (Planner::default(), Layout::for_case(case)),
            );
        h.run();
        let add = "Add two half bins";
        let resize = "Split into two half bins";
        assert_eq!(h.query_by_label(add).is_some(), case != Case::Large);
        h.get_by_label("Add 1 × 1").click();
        h.run();
        if case == Case::Large {
            assert!(h.query_by_label(resize).is_none());
            assert_eq!(h.state().1.tiles[0].bin.units(), [1., 1.]);
            continue;
        }
        h.get_by_label(resize).click();
        h.run();
        assert_eq!(h.state().1.tiles[0].bin.units(), [1., 0.5]);
        assert_eq!(h.state().1.tiles.len(), 2);
        assert_eq!(h.state().1.tiles[1].start(), [1, 2]);
        h.state_mut().0.clear_selection();
        h.run();
        h.get_by_label(add).click();
        h.run();
        let p = &h.state().1;
        assert_eq!(p.tiles.len(), 4);
        assert_eq!(p.tiles[2].start(), [3, 1]);
        assert_eq!(p.tiles[3].start(), [3, 2]);
        assert_eq!(p.used_cells(), 2.);
        p.validate().unwrap();
    }
}

#[test]
fn labelled_pair_reports_clearance_before_splitting() {
    for case in [Case::Medium, Case::Legacy] {
        let mut p = Layout::for_case(case);
        let mut b = case.bin();
        b.finish.label = crate::bin::Label::Snap;
        p.tiles.push(Tile::new(0, 0, b));
        for thickness in [1.2, 0.9] {
            p.tiles[0].bin.hf.as_mut().unwrap().wall = thickness;
            let original = p.clone();
            assert!(p.split_hf_cell(0, false).unwrap_err().contains("0.85 mm"));
            assert_eq!(p, original);
        }
        p.tiles[0].bin.hf.as_mut().unwrap().wall = 0.85;
        p.split_hf_cell(0, false).unwrap();
        assert_eq!(p.tiles.len(), 2);
    }
}

#[test]
fn dragging_from_a_disabled_strip_identifies_the_axis() {
    use egui_kittest::Harness;
    let mut p = Layout {
        width: 105.,
        depth: 84.,
        half_edges: [false, false, false, true],
        ..Default::default()
    };
    let mut tile = Tile::new(0, 0, p.new_bin(1, 1));
    tile.bin.set_half_units([1, 2]);
    tile.set_start([0, 1]);
    p.tiles.push(tile);
    p.validate().unwrap();
    let mut h = Harness::builder()
        .with_size(vec2(516., 416.))
        .build_ui_state(
            |ui, (planner, p)| planner.board(ui, p),
            (Planner::default(), p.clone()),
        );
    let a = egui::pos2(54., 110.);
    let b = egui::pos2(175., 110.);
    for half in [false, true] {
        h.state_mut().1.half_grid[0] = half;
        h.hover_at(a);
        h.run();
        h.drag_at(a);
        h.run();
        h.hover_at(b);
        h.run();
        h.drop_at(b);
        h.run();
        if !half {
            assert_eq!(h.state().1, p);
            assert!(
                h.state()
                    .0
                    .placement_error
                    .as_ref()
                    .unwrap()
                    .contains("Half grid X")
            );
        } else {
            assert_eq!(h.state().1.tiles[0].start(), [1, 1]);
        }
    }
}

#[test]
fn pairs_require_one_empty_cell_and_commit_together() {
    use crate::project::History;
    let mut plan = Layout {
        width: 2.,
        depth: 1.,
        ..Layout::for_case(Case::Medium)
    };
    let mut tile = Tile::new(0, 0, plan.new_bin(1, 1));
    tile.bin.set_half_units([2, 1]);
    let mut other = tile.clone();
    other.set_start([3, 2]);
    plan.tiles = vec![tile.clone(), other];
    plan.validate().unwrap();
    let before = plan.clone();
    assert!(plan.add_hf_pair(tile.clone(), None).is_err());
    assert_eq!(plan, before);
    let mut planner = Planner {
        hf_pairs: true,
        ..Default::default()
    };
    planner.choose(&mut plan, Section::Main, 1, 2).unwrap();
    assert_eq!(plan.tiles.len(), 3);
    assert_eq!(plan.tiles[2].start(), [1, 2]);
    plan.tiles.clear();
    let mut h = History::default();
    tile.bin.finish.label = crate::bin::Label::Snap;
    let mut label = crate::labels::Label::sample();
    label.set_caption("M4");
    tile.attach(label, None);
    let error = plan.add_hf_pair(tile.clone(), None).unwrap_err();
    assert!(error.contains("9 mm"));
    assert!(plan.tiles.is_empty());
    tile.bin.hf.as_mut().unwrap().wall = 0.8;
    plan.add_hf_pair(tile, None).unwrap();
    assert!(plan.tiles.iter().all(|t| t.labels.is_some()));
    assert_ne!(plan.tiles[0].labels, plan.tiles[1].labels);
    plan.validate().unwrap();
    let jobs = plan.jobs(&[]).unwrap();
    assert_eq!(
        jobs.iter()
            .filter(|j| j.bin().is_some())
            .map(|j| j.copies())
            .sum::<u16>(),
        2
    );
    h.set_layout(plan.clone()).unwrap();
    h.undo();
    assert!(h.project().layout.tiles.is_empty());
    h.redo();
    assert_eq!(h.project().layout, plan);
    let mut single = plan.tiles[0].clone();
    single.name = "M4".into();
    single.bin.set_half_units([2, 2]);
    plan.tiles = vec![single];
    plan.split_hf_cell(0, false).unwrap();
    assert_eq!(plan.tiles[0].name, "M4");
    assert!(plan.tiles[0].labels.is_some());
    assert!(plan.tiles[1].labels.is_none() && plan.tiles[1].name.is_empty());
}

#[test]
fn hf_long_edge_pairs() {
    use crate::project::{Project, open, save};
    let mut engine = scad_engine::Engine::default();
    for case in [Case::Medium, Case::Legacy, Case::Large] {
        let mut p = Layout::for_case(case);
        let mut b = case.bin();
        b.half[1] = true;
        let model = b.render(&mut engine, &|| false).unwrap();
        let scad_engine::Geometry::Solid(m) = model.as_ref() else {
            panic!()
        };
        let size = m.bounds().unwrap().size();
        let h = case.preset();
        assert!((size[0] + h.gap - h.pitch_x).abs() < 0.01);
        assert!((2. * (size[1] + h.gap_y) - h.pitch_y).abs() < 0.01);
        for _ in 0..2 {
            p.add(Tile::new(0, 0, b.clone())).unwrap();
        }
        assert_eq!(p.tiles[0].start(), [1, 1]);
        assert_eq!(p.tiles[1].start(), [1, 2]);
        assert_eq!(p.used_cells(), 1.);
        let mut planner = Planner {
            hf_pairs: true,
            ..Default::default()
        };
        for section in [Section::Left, Section::Right] {
            if case == Case::Large {
                planner.choose(&mut p, section, 1, 1).unwrap();
                assert_eq!(p.tiles.last().unwrap().span(), [2, 2]);
                continue;
            }
            let n = p.tiles.len();
            planner.choose(&mut p, section, 2, 1).unwrap();
            assert_eq!(p.tiles.len(), n + 2);
            assert_eq!(p.tiles[n].start(), [1, 1]);
            assert_eq!(p.tiles[n + 1].start(), [2, 1]);
            assert_eq!(p.tiles.last().unwrap().span(), [1, 2]);
        }
        p.validate().unwrap();
        assert_eq!(p.used_cells(), 3.);
        assert!(!p.tiles[1].placed_bin().half_pitch);
        let jobs = p.jobs(&[]).unwrap();
        let project = Project {
            layout: p,
            jobs,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hf.mwb");
        save(&path, &project).unwrap();
        assert_eq!(open(&path).unwrap(), project);
        b.half = [true, false];
        assert!(b.validate().is_err());
    }
}

#[test]
fn draw_move_and_reject_overlap() {
    use egui_kittest::Harness;
    let mut h = Harness::builder()
        .with_size(vec2(516., 366.))
        .build_ui_state(
            |ui, (planner, p)| planner.board(ui, p),
            (Planner::default(), Layout::default()),
        );
    let mut drag = |a, b| {
        h.hover_at(a);
        h.run();
        h.drag_at(a);
        h.run();
        h.hover_at(b);
        h.run();
        h.drop_at(b);
        h.run();
        h.state().1.clone()
    };
    let pt = |x: f32, y: f32| egui::pos2(33. + 50. * x, 33. + 50. * y);
    let p = drag(pt(0., 0.), pt(1., 2.));
    assert_eq!(p.tiles, vec![Tile::new(0, 0, Bin::default())]);
    let moved = drag(pt(1., 1.), pt(4., 3.));
    assert_eq!(moved.tiles, vec![Tile::new(3, 2, Bin::default())]);
    assert_eq!(drag(pt(2., 2.), pt(4., 4.)), moved);
}

#[test]
fn draw_and_move_half_bins_in_both_directions() {
    use egui_kittest::Harness;
    let mut h = Harness::builder()
        .with_size(vec2(516., 366.))
        .build_ui_state(
            |ui, (planner, p)| planner.board(ui, p),
            (
                Planner::default(),
                Layout {
                    half_grid: [true; 2],
                    ..Default::default()
                },
            ),
        );
    let mut drag = |a, b| {
        h.hover_at(a);
        h.run();
        h.drag_at(a);
        h.run();
        h.hover_at(b);
        h.run();
        h.drop_at(b);
        h.run();
        h.state().1.clone()
    };
    let pt = |x: f32, y: f32| egui::pos2(20. + 25. * x, 20. + 25. * y);
    let p = drag(pt(0., 0.), pt(2., 1.));
    assert_eq!(p.tiles[0].bin.units(), [1.5, 1.]);
    let p = drag(pt(1., 1.), pt(2., 2.));
    assert_eq!(p.regions()[0].rect(&p.tiles[0]), [21., 21., 63., 42.]);
    drag(pt(0., 0.), pt(0., 2.));
    let p = drag(pt(1., 0.), pt(3., 0.));
    assert_eq!(p.tiles.len(), 3);
    assert_eq!(p.tiles[1].bin.units(), [0.5, 1.5]);
    assert_eq!(p.tiles[2].bin.units(), [1.5, 0.5]);
    p.validate().unwrap();
}

#[test]
fn draw_and_move_between_handle_sections() {
    use egui_kittest::Harness;
    let mut h = Harness::builder()
        .with_size(vec2(422., 320.))
        .build_ui_state(
            |ui, (planner, p)| planner.board(ui, p),
            (Planner::default(), Layout::for_case(Case::Medium)),
        );
    let mut drag = |a, b| {
        h.hover_at(a);
        h.run();
        h.drag_at(a);
        h.run();
        h.hover_at(b);
        h.run();
        h.drop_at(b);
        h.run();
        h.state().1.clone()
    };
    let left = egui::pos2(36., 250.);
    let drawn = drag(left, egui::pos2(36., 290.));
    let t = &drawn.tiles[0];
    assert_eq!((t.section, t.bin.width, t.bin.depth), (Section::Left, 2, 1));
    assert_eq!(drag(left, egui::pos2(200., 250.)), drawn);
    let moved = drag(left, egui::pos2(335., 250.));
    assert_eq!(moved.tiles[0].section, Section::Right);
    moved.validate().unwrap();
}

#[test]
fn hover_actions_customize_and_delete_only_the_target_bin() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut p = Layout::default();
    p.tiles.push(Tile::new(0, 0, Bin::default()));
    let mut second = Bin::web_preset();
    second.columns = 2;
    p.tiles.push(Tile::new(2, 0, second));
    let mut h = Harness::builder()
        .with_size(vec2(516., 366.))
        .build_ui_state(
            |ui, (planner, plan)| planner.board(ui, plan),
            (Planner::default(), p),
        );
    h.hover_at(egui::pos2(150., 33.));
    h.run();
    h.get_by_label("Customize").click();
    h.run();
    assert_eq!(h.state().0.selected, Some(1));
    assert!(h.state().0.reveal_editor);
    h.hover_at(egui::pos2(150., 33.));
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(h.state().0.selected, None);
    assert_eq!(h.state().1.tiles, [Tile::new(0, 0, Bin::default())]);
}

#[test]
fn selected_bin_uses_the_designer_controls() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut p = Layout::default();
    p.tiles.push(Tile::new(0, 0, Bin::default()));
    let mut h = Harness::builder()
        .with_context_setup(crate::shell::fonts)
        .with_size(vec2(320., 1200.))
        .build_ui_state(
            |ui, (planner, plan)| planner.edit(ui, plan).unwrap(),
            (
                Planner {
                    selected: Some(0),
                    ..Default::default()
                },
                p,
            ),
        );
    h.run();
    h.get_by_label("Interior").click();
    h.run();
    h.get_by_label("Finger scoop").click();
    h.run();
    assert!(h.state().1.tiles[0].bin.scoop);
    h.state().1.validate().unwrap();
}
