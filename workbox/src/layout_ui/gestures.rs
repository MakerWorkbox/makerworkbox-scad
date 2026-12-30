use super::*;
use crate::hf::shape;

type Cell = (Section, u8, u8);

#[derive(Clone, Copy)]
enum Action {
    Place(Cell, Option<usize>),
    Resize(usize, usize, egui::Pos2),
    Paint(bool, egui::Pos2),
}

pub(super) struct Gesture {
    action: Action,
    before: Box<Layout>,
}

#[derive(PartialEq)]
struct DraftTarget {
    case: Option<Case>,
    bounds: [[u8; 2]; 2],
    edited: Option<(usize, Cells)>,
}

#[derive(Default)]
pub(super) struct Draft {
    target: Option<DraftTarget>,
    steps: Vec<Cells>,
    index: usize,
}

pub(super) fn bit((section, x, y): Cell) -> u64 {
    if x == 0 || y == 0 {
        return 0;
    }
    shape::bit(section, (x - 1) / 2, (y - 1) / 2)
}

// Masks store absolute HF cells. A translation must preserve every physical rectangle,
// including cells across the seam between the main grid and the rotated sections.
fn translate(case: Case, mask: u64, from: Cell, to: Cell) -> Result<u64, String> {
    let cells = shape::cells(case, u64::MAX);
    let anchor = |at| cells.iter().find(|c| c.bit == bit(at)).map(|c| c.rect);
    let a = anchor(from).ok_or("Grab a cell of this bin.")?;
    let b = anchor(to).ok_or("Choose a cell inside the case.")?;
    let mut result = 0;
    for c in cells.iter().filter(|c| c.bit & mask != 0) {
        let mut target = c.rect;
        target[0] += b[0] - a[0];
        target[1] += b[1] - a[1];
        let found = cells
            .iter()
            .find(|d| (0..4).all(|j| (d.rect[j] - target[j]).abs() < 0.001))
            .ok_or("The footprint doesn't fit here. Use Edit cells to change its shape.")?;
        result |= found.bit;
    }
    Ok(result)
}

fn relocate(
    p: &mut Layout,
    i: usize,
    from: Option<Cell>,
    (section, x, y): Cell,
) -> Result<(), String> {
    let tile = &mut p.tiles[i];
    if let (Some(case), Some(mask)) = (p.case, tile.bin.shape) {
        let anchor = from
            .or_else(|| {
                shape::cells(case, mask)
                    .first()
                    .map(|c| (c.section, c.x * 2 + 1, c.y * 2 + 1))
            })
            .ok_or("Select a bin to move.")?;
        tile.bin.shape = Some(translate(case, mask, anchor, (section, x, y))?);
    } else {
        let mut start = [x, y];
        if let Some((source, sx, sy)) = from
            && source == section
        {
            for (axis, origin) in tile.start().into_iter().enumerate() {
                let delta = i16::from(start[axis]) - i16::from([sx, sy][axis]);
                start[axis] = u8::try_from(i16::from(origin) + delta)
                    .map_err(|_| "Move the entire bin inside the grid.")?;
            }
        }
        tile.section = section;
        tile.set_start(start);
    }
    Ok(())
}

fn grips(r: Rect) -> [egui::Pos2; 4] {
    [
        r.left_center(),
        r.center_top(),
        r.right_center(),
        r.center_bottom(),
    ]
}

impl Planner {
    pub(super) fn move_snap(
        &self,
        p: &Layout,
        index: Option<usize>,
        (s, x, y): Cell,
    ) -> Option<[u8; 2]> {
        let mut pt = self.snap(p, s, x, y)?;
        // Existing HF halves remain independently movable even when drawing full cells.
        if p.case.is_some() && index.is_some_and(|i| p.tiles[i].bin.half[1]) {
            let axis = usize::from(s == Section::Main);
            pt[axis] = [x, y][axis];
        }
        Some(pt)
    }
    pub(super) fn track_cells(&mut self, p: &Layout) {
        let Some(mask) = &self.footprint else {
            self.draft = Draft::default();
            return;
        };
        let edited = self
            .selected
            .filter(|_| self.bin_panel)
            .and_then(|i| Some((i, Cells::for_tile(p.tiles.get(i)?).ok()?)));
        let missing = self.bin_panel && edited.is_none();
        let target = Some(DraftTarget {
            case: p.case,
            bounds: p.regions()[0].bounds(),
            edited,
        });
        if missing || (self.draft.target.is_some() && self.draft.target != target) {
            self.draft = Draft::default();
            self.footprint = None;
            self.drag = None;
            self.placement_error = Some("The bin changed. Open Edit cells again.".into());
            return;
        }
        self.draft.target = target;
        if self.drag.is_none() && self.draft.steps.get(self.draft.index) != Some(mask) {
            self.draft.steps.truncate(self.draft.index + 1);
            if self.draft.steps.len() == 100 {
                self.draft.steps.remove(0);
            }
            self.draft.steps.push(mask.clone());
            self.draft.index = self.draft.steps.len() - 1;
        }
    }

    pub(crate) fn cell_history(&self) -> Option<(bool, bool)> {
        self.footprint.as_ref().map(|_| {
            (
                self.drag.is_some() || self.draft.index > 0,
                self.draft.index + 1 < self.draft.steps.len(),
            )
        })
    }

    pub(crate) fn undo_cells(&mut self, redo: bool) -> bool {
        if self.footprint.is_none() {
            return false;
        }
        if self.drag.take().is_none() {
            if redo {
                self.draft.index =
                    (self.draft.index + 1).min(self.draft.steps.len().saturating_sub(1));
            } else {
                self.draft.index = self.draft.index.saturating_sub(1);
            }
        }
        if let Some(mask) = self.draft.steps.get(self.draft.index) {
            self.footprint = Some(mask.clone());
        }
        self.placement_error = None;
        true
    }
    pub(crate) fn cancel_cells(&mut self) {
        self.footprint = None;
        self.draft = Draft::default();
        self.drag = None;
        self.placement_error = None;
    }

    pub(super) fn start_cells(&mut self, ui: &Ui) {
        self.draft = Draft::default();
        self.reserving = false;
        self.moving = false;
        self.drag = None;
        self.resize = None;
        self.reveal_editor = false;
        self.placement_error = None;
        if self.mode == Mode::Model {
            self.mode = Mode::Layout;
        }
        crate::shell::show_canvas(ui, "drawer-settings");
        ui.ctx().request_repaint();
    }

    pub(super) fn apply_cells(&mut self, p: &mut Layout, mask: Cells) -> Result<(), String> {
        let mut trial = p.clone();
        let index = if self.bin_panel {
            let i = self
                .selected
                .filter(|&i| i < p.tiles.len())
                .ok_or("Select a bin.")?;
            trial.tiles[i] = mask.tile(p, Some(&p.tiles[i]))?;
            i
        } else {
            trial.tiles.push(mask.tile(p, None)?);
            trial.tiles.len() - 1
        };
        trial.validate()?;
        self.selected = Some(index);
        *p = trial;
        self.reveal_editor = true;
        self.footprint = None;
        self.drag = None;
        Ok(())
    }

    pub(super) fn cell_toolbar(&mut self, ui: &mut Ui, p: &mut Layout) {
        if let Some(mask) = self.footprint.as_ref() {
            let count = mask.area();
            if ui
                .button(if self.bin_panel {
                    "Apply footprint"
                } else {
                    "Create bin"
                })
                .clicked()
            {
                self.placement_error = self.apply_cells(p, mask.clone()).err();
            }
            if ui.button("Cancel edit").clicked() {
                self.cancel_cells();
            }
            ui.label(format!("{count} cells"));
        } else {
            if let Some(tile) = self.selected.and_then(|i| p.tiles.get(i))
                && ui
                    .button("Edit cells")
                    .on_hover_text("Add or remove cells from the selected bin.")
                    .clicked()
            {
                match Cells::for_tile(tile) {
                    Ok(cells) => {
                        self.bin_panel = true;
                        self.footprint = Some(cells);
                        self.start_cells(ui);
                    }
                    Err(e) => self.placement_error = Some(e),
                }
            }
            if ui.button("Custom bin").clicked() {
                self.bin_panel = false;
                self.footprint = Some(Cells::default());
                self.start_cells(ui);
            }
        }
    }

    pub(super) fn move_to(&self, p: &mut Layout, i: usize, at: Cell) -> Result<(), String> {
        let mut trial = p.clone();
        relocate(&mut trial, i, None, at)?;
        trial.validate()?;
        *p = trial;
        Ok(())
    }

    pub(super) fn selected_rect(
        &self,
        p: &Layout,
        bounds: &impl Fn(&Tile) -> Rect,
    ) -> Option<(usize, Rect)> {
        let i = self.selected?;
        let tile = p.tiles.get(i)?;
        (!self.moving && !self.reserving && self.footprint.is_none() && tile.bin.rectangular())
            .then(|| (i, bounds(tile)))
    }

    pub(super) fn grips_2d(&self, ui: &Ui, p: &Layout, bounds: &impl Fn(&Tile) -> Rect) {
        if let Some((_, r)) = self.selected_rect(p, bounds) {
            for pos in grips(r) {
                let radius = (r.width().min(r.height()) / 5.).clamp(2., 5.);
                ui.painter().circle(
                    pos,
                    radius,
                    accent(ui),
                    Stroke::new(1.5, ui.visuals().panel_fill),
                );
            }
        }
    }

    pub(super) fn gestures(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        p: &mut Layout,
        scale: f32,
        pick: &impl Fn(egui::Pos2) -> Option<Cell>,
        bounds: &impl Fn(&Tile) -> Rect,
    ) -> Vec<(Tile, bool)> {
        let mut ghosts = vec![];
        let (press, pointer, down, cancel) = ui.input(|i| {
            (
                i.pointer.press_origin(),
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                !i.focused || i.key_pressed(egui::Key::Escape),
            )
        });
        if cancel || self.drag.as_ref().is_some_and(|d| *d.before != *p) {
            self.drag = None;
            return ghosts;
        }
        let grip = |at: egui::Pos2| {
            let (i, rect) = self.selected_rect(p, bounds)?;
            let limit = (rect.width().min(rect.height()) * 0.34).clamp(4., 11.);
            let edge = grips(rect)
                .iter()
                .position(|pos| pos.distance(at) <= limit)?;
            Some((i, edge))
        };
        let hit = |(s, x, y)| p.tiles.iter().position(|t| t.covers(s, x, y));
        let hover = pointer.filter(|_| response.hovered());
        let resizing = match self.drag.as_ref().map(|d| d.action) {
            Some(Action::Resize(_, edge, _)) => Some(edge),
            _ => hover.and_then(grip).map(|(_, edge)| edge),
        };
        if let Some(edge) = resizing {
            ui.ctx().set_cursor_icon(if edge % 2 == 0 {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        } else if self.footprint.is_some() && hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if matches!(
            self.drag.as_ref().map(|d| d.action),
            Some(Action::Place(_, Some(_)))
        ) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if !self.reserving && !self.moving && hover.and_then(pick).and_then(hit).is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        if !self.reserving
            && !self.moving
            && response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = press
        {
            let action = if let Some((i, edge)) = grip(pos) {
                Some(Action::Resize(i, edge, pos))
            } else if let Some(at @ (s, x, y)) = pick(pos) {
                if let Some(mask) = &self.footprint {
                    Some(Action::Paint(!mask.has(at), pos))
                } else if let Some([sx, sy]) = self.move_snap(p, hit(at), (s, x, y)) {
                    Some(Action::Place((s, sx, sy), hit(at)))
                } else {
                    self.placement_error = Some(p.edge_hint(x, y));
                    None
                }
            } else {
                None
            };
            self.drag = action.map(|action| Gesture {
                action,
                before: Box::new(p.clone()),
            });
        }
        if response.clicked()
            && let Some((section, x, y)) = pointer.and_then(pick)
        {
            if resizing.is_none() {
                self.placement_error = self.choose(p, section, x, y).err();
                ui.ctx().request_repaint();
            }
            return ghosts;
        }
        let Some(mut drag) = self.drag.take() else {
            return ghosts;
        };
        let Some(pos) = pointer else {
            if down {
                self.drag = Some(drag);
            }
            return ghosts;
        };
        let done = response.drag_stopped();
        if let Action::Paint(add, last) = drag.action {
            if self.footprint.is_some() {
                let n = (pos.distance(last) / 2.).ceil().clamp(1., 4096.) as usize;
                let mut previous = None;
                self.placement_error = None;
                for j in 0..=n {
                    if let Some(at) = pick(last.lerp(pos, j as f32 / n as f32))
                        && previous != Some(at)
                    {
                        previous = Some(at);
                        if let Err(e) = self.paint_cell(p, at, add) {
                            self.placement_error = Some(e);
                        }
                    }
                }
                drag.action = Action::Paint(add, pos);
            }
            if down && !done {
                self.drag = Some(drag);
            }
            return ghosts;
        }
        let mut trial = p.clone();
        let mut indices = vec![];
        let result = (|| -> Result<(), String> {
            match drag.action {
                Action::Paint(..) => unreachable!(),
                Action::Resize(i, edge, origin) => {
                    let tile = &p.tiles[i];
                    let region = p
                        .regions()
                        .into_iter()
                        .find(|r| r.section == tile.section)
                        .ok_or("Choose a bin inside the grid.")?;
                    let axis = edge % 2;
                    let step = self.steps(p, tile.section)[axis];
                    let pixels = region.pitch[axis] as f32 * scale * f32::from(step) / 2.;
                    let delta = ((pos - origin)[axis] / pixels).round() as i32;
                    trial.tiles[i] = resize::resized(tile, region, edge, delta, step);
                    indices.push(i);
                }
                Action::Place(from @ (start, sx, sy), index) => {
                    let (s, a, b) = pick(pos).ok_or("Drop the bin inside the grid.")?;
                    let [x, y] = self
                        .move_snap(p, index, (s, a, b))
                        .ok_or_else(|| p.edge_hint(a, b))?;
                    if let Some(i) = index {
                        indices.push(i);
                        let t = &p.tiles[i];
                        if t.bin.rectangular()
                            && let Some(j) = p.tiles.iter().position(|other| {
                                other.bin.rectangular()
                                    && other.covers(s, a, b)
                                    && other.bin.half_units() == t.bin.half_units()
                            })
                            && j != i
                        {
                            trial.tiles[i].section = s;
                            trial.tiles[i].set_start(p.tiles[j].start());
                            trial.tiles[j].section = p.tiles[i].section;
                            trial.tiles[j].set_start(p.tiles[i].start());
                            indices.push(j);
                        } else {
                            relocate(&mut trial, i, Some(from), (s, x, y))?;
                        }
                    } else {
                        if start != s {
                            return Err("Draw within one section, or use Custom bin.".into());
                        }
                        let [dx, dy] = self.steps(p, s);
                        let tile = Self::draw_tile(
                            p,
                            s,
                            [x.min(sx), y.min(sy)],
                            [sx.abs_diff(x) + dx, sy.abs_diff(y) + dy],
                        );
                        let first = trial.tiles.len();
                        if let Err(e) = self.place(&mut trial, tile.clone()) {
                            trial.tiles.push(tile);
                            indices.push(first);
                            return Err(e);
                        }
                        indices.extend(first..trial.tiles.len());
                        return Ok(());
                    }
                }
            }
            trial.validate()
        })();
        if done {
            self.placement_error = result.err();
            if self.placement_error.is_none() {
                *p = trial;
                self.selected = indices.first().copied();
                self.reveal_editor = true;
            }
            ui.ctx().request_repaint();
        } else if down {
            if result.is_err() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
            }
            let label = if result.is_ok()
                && indices.len() == 2
                && matches!(drag.action, Action::Place(_, Some(_)))
            {
                Some("Swap bins".to_owned())
            } else if let Action::Resize(i, _, _) = drag.action {
                let [w, d] = trial.tiles[i].bin.units();
                Some(format!("{w} × {d}"))
            } else {
                None
            };
            if let Some(label) = label {
                let paint = ui
                    .ctx()
                    .layer_painter(egui::LayerId::new(egui::Order::Tooltip, response.id));
                let text = paint.layout_no_wrap(
                    label,
                    FontId::proportional(13.),
                    ui.visuals().text_color(),
                );
                let at = pos - vec2(text.size().x / 2., 32.);
                paint.rect_filled(
                    Rect::from_min_size(at, text.size()).expand(4.),
                    4,
                    ui.visuals().panel_fill,
                );
                paint.galley(at, text, ui.visuals().text_color());
            }
            ghosts.extend(
                indices
                    .into_iter()
                    .map(|i| (trial.tiles[i].clone(), result.is_ok())),
            );
            self.drag = Some(drag);
        }
        ghosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, pos2};
    use egui_kittest::Harness;

    fn drag(planner: Planner, plan: Layout, from: Pos2, to: Pos2) -> (Planner, Layout) {
        let mut h = Harness::builder()
            .with_size(vec2(516., 366.))
            .build_ui_state(|ui, (planner, p)| planner.board(ui, p), (planner, plan));
        h.hover_at(from);
        h.run();
        h.drag_at(from);
        h.run();
        h.hover_at(to);
        h.run();
        h.drop_at(to);
        h.run();
        let (pl, layout) = h.state_mut();
        (std::mem::take(pl), layout.clone())
    }

    fn center(p: &Layout, x: f32, y: f32) -> Pos2 {
        let [w, d] = p.area().map(|v| v as f32);
        let s = (500. / w).min(350. / d);
        let r = p.regions()[0];
        pos2(258., 183.)
            + vec2(
                r.origin[0] as f32 + (x + 0.5) * r.pitch[0] as f32 - w / 2.,
                r.origin[1] as f32 + (y + 0.5) * r.pitch[1] as f32 - d / 2.,
            ) * s
    }

    #[test]
    fn extend_rectangles_and_reselect_each_arm() {
        use egui_kittest::kittest::Queryable;
        for mut p in [Layout::default(), Layout::for_case(Case::Large)] {
            p.tiles.clear();
            let mut original = Tile::new(0, 0, p.new_bin(2, 1));
            original.name = "Bits".into();
            p.tiles.push(original);
            p.tiles.push(Tile::new(1, 1, p.new_bin(1, 1)));
            p.validate().unwrap();
            let mut h = Harness::builder()
                .with_context_setup(crate::shell::fonts)
                .build_ui_state(
                    |ui, (pl, p)| {
                        pl.track_cells(p);
                        pl.cell_toolbar(ui, p);
                    },
                    (
                        Planner {
                            selected: Some(0),
                            ..Default::default()
                        },
                        p,
                    ),
                );
            h.run();
            h.get_by_label("Edit cells").click();
            h.run();
            let (pl, p) = h.state_mut();
            pl.choose(p, Section::Main, 1, 3).unwrap();
            assert!(!p.tiles[0].covers(Section::Main, 1, 3));
            h.run();
            h.get_by_label("Apply footprint").click();
            h.run();
            let (pl, p) = h.state_mut();
            assert_eq!(pl.placement_error, None);
            assert_eq!(p.tiles.len(), 2);
            assert_eq!(p.tiles[0].name, "Bits");
            assert_eq!(p.used_cells(), 4.);
            for (x, y) in [(1, 3), (3, 1), (1, 1)] {
                pl.choose(p, Section::Main, 3, 3).unwrap();
                assert_eq!(pl.selected, Some(1));
                pl.choose(p, Section::Main, x, y).unwrap();
                assert_eq!(pl.selected, Some(0));
            }
            p.validate().unwrap();
        }
    }

    #[test]
    fn move_l_shape_by_second_cell() {
        let mut p = Layout::for_case(Case::Large);
        p.add(shape::tile(Case::Large, 1027)).unwrap();
        let a = center(&p, 1., 0.);
        let b = center(&p, 5., 1.);
        let (_, p) = drag(Planner::default(), p, a, b);
        assert_eq!(p.tiles[0].bin.shape, Some(1027 << 14));
        assert_eq!(p.tiles[0].start(), [1, 1]);
        p.validate().unwrap();
    }

    #[test]
    fn draft_strokes_survive_renaming_and_undo_before_applying() {
        let mut p = Layout::for_case(Case::Large);
        p.add(shape::tile(Case::Large, 3)).unwrap();
        let mut pl = Planner {
            footprint: Some(3.into()),
            bin_panel: true,
            selected: Some(0),
            ..Default::default()
        };
        pl.track_cells(&p);
        pl.footprint = Some(7.into());
        p.tiles[0].name = "Bits".into();
        pl.track_cells(&p);
        assert_eq!(pl.footprint, Some(7.into()));
        assert!(pl.undo_cells(false));
        assert_eq!(pl.cell_history(), Some((false, true)));
        assert_eq!(pl.footprint, Some(3.into()));
        assert!(pl.undo_cells(true));
        assert_eq!(pl.cell_history(), Some((true, false)));
        assert_eq!(pl.footprint, Some(7.into()));
        assert!(pl.apply_cells(&mut p, 5.into()).is_err());
        assert_eq!(p.tiles[0].bin.shape, Some(3));
        pl.apply_cells(&mut p, 7.into()).unwrap();
        assert_eq!(p.tiles[0].name, "Bits");
        assert_eq!(p.tiles[0].bin.shape, Some(7));
    }

    #[test]
    fn move_across_front_sections_and_reject_changed_pitch() {
        let a = (Section::Left, 1, 1);
        let b = (Section::Right, 1, 1);
        let mask = 3 << 40;
        assert_eq!(translate(Case::Large, mask, a, b).unwrap(), 3 << 44);
        assert!(translate(Case::Large, mask, a, (Section::Main, 1, 1)).is_err());
    }

    #[test]
    fn west_and_north_grips_keep_opposite_edges_fixed() {
        let mut p = Layout::default();
        p.tiles.push(Tile::new(2, 2, Bin::default()));
        let pl = Planner {
            selected: Some(0),
            ..Default::default()
        };
        let (pl, p) = drag(pl, p, pos2(110., 183.), pos2(60., 183.));
        let (_, p) = drag(pl, p, pos2(133., 110.), pos2(133., 60.));
        assert_eq!(p.tiles[0].start(), [3, 3]);
        assert_eq!(p.tiles[0].span(), [6, 8]);
    }

    #[test]
    fn resize_selected_right_edge_on_half_grid() {
        let mut p = Layout {
            half_grid: [true, false],
            ..Default::default()
        };
        p.tiles.push(Tile::new(0, 0, Bin::default()));
        let pl = Planner {
            selected: Some(0),
            ..Default::default()
        };
        let (_, p) = drag(pl, p, pos2(105., 83.), pos2(130., 83.));
        assert_eq!(p.tiles[0].span(), [5, 6]);
        assert_eq!(p.tiles[0].start(), [1, 1]);
    }

    #[test]
    fn exchange_named_bins_in_place() {
        let mut p = Layout::default();
        for (x, name) in [(0, "Drills"), (2, "Taps")] {
            let mut t = Tile::new(x, 0, Bin::default());
            t.name = name.into();
            p.tiles.push(t);
        }
        let (pl, p) = drag(Planner::default(), p, pos2(58., 83.), pos2(158., 83.));
        assert_eq!(pl.selected, Some(0));
        assert_eq!(p.tiles[0].x, 2);
        assert_eq!(p.tiles[1].x, 0);
        assert_eq!(p.tiles[0].name, "Drills");
        p.validate().unwrap();
    }

    #[test]
    fn brush_fills_skipped_cells_and_erases_a_stroke() {
        let p = Layout::for_case(Case::Large);
        let a = center(&p, 1., 0.);
        let b = center(&p, 5., 0.);
        let c = center(&p, 4., 0.);
        let (pl, p) = drag(
            Planner {
                footprint: Some(0.into()),
                ..Default::default()
            },
            p,
            a,
            b,
        );
        assert_eq!(pl.footprint, Some(62.into()));
        let (pl, p) = drag(pl, p, b, c);
        assert_eq!(pl.footprint, Some(14.into()));
        assert!(p.tiles.is_empty());
    }
}
