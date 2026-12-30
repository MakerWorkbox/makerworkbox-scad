use super::*;
use crate::project::Project;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Mode {
    Model,
    #[default]
    Layout,
    Split,
}

pub(super) struct Split(f32);

impl Default for Split {
    fn default() -> Self {
        Self(0.5)
    }
}

pub(super) fn pane(ui: &mut Ui, id: &str, rect: Rect) -> Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    child.shrink_clip_rect(rect);
    child
}

impl Split {
    pub(super) fn panes(&mut self, ui: &mut Ui, mode: Mode) -> (Option<Rect>, Option<Rect>) {
        let area = ui.available_rect_before_wrap();
        if mode == Mode::Layout {
            return (Some(area), None);
        }
        if mode == Mode::Model {
            return (None, Some(area));
        }
        let horizontal = area.width() > area.height() * 1.15;
        let span = if horizontal {
            area.width()
        } else {
            area.height()
        };
        let gap = 10_f32.min(span.max(0.) * 0.08);
        let space = (span - gap).max(1.);
        let divide = |ratio: f32| {
            let mut first = area;
            let mut second = area;
            let mut bar = area;
            if horizontal {
                first.max.x = area.left() + space * ratio;
                second.min.x = first.right() + gap;
                bar.min.x = first.right();
                bar.max.x = second.left();
            } else {
                first.max.y = area.top() + space * ratio;
                second.min.y = first.bottom() + gap;
                bar.min.y = first.bottom();
                bar.max.y = second.top();
            }
            (first, bar, second)
        };
        let id = ui.scope_id().with("layout-divider");
        let divider = ui
            .interact(divide(self.0).1, id, Sense::click_and_drag())
            .on_hover_cursor(if horizontal {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            })
            .on_hover_text("Drag to resize. Double-click to reset.");
        if divider.double_clicked() {
            self.0 = 0.5;
        } else if divider.dragged() {
            let delta = divider.drag_delta();
            let change = if horizontal { delta.x } else { delta.y };
            self.0 = (self.0 + change / space).clamp(0.25, 0.75);
        }
        let (first, bar, second) = divide(self.0);
        let color = if divider.hovered() || divider.dragged() {
            accent(ui)
        } else {
            ui.visuals().weak_text_color()
        };
        let len = if horizontal {
            vec2(0., 18.)
        } else {
            vec2(18., 0.)
        };
        ui.painter().line_segment(
            [bar.center() - len, bar.center() + len],
            Stroke::new(3., color),
        );
        (Some(first), Some(second))
    }
}

impl Planner {
    fn request(&self, project: &Project) -> Result<Request, String> {
        let plan = self.plan(project);
        if self.interior {
            let case = project
                .rugged
                .as_ref()
                .ok_or("Open the linked case first.")?;
            case.check_plan(plan)?;
            Ok(Request::Case(
                case.clone(),
                crate::cases::Part::Open,
                120,
                true,
                Some(Box::new(plan.clone())),
            ))
        } else {
            Ok(Request::Layout(plan.clone()))
        }
    }

    pub(super) fn refresh(&mut self, ui: &Ui, frame: &eframe::Frame, project: &Project, rev: u64) {
        // Only committed history snapshots receive a revision. A rejected edit
        // must never leave a draft mesh tagged with the committed revision.
        if self.requested != Some(rev) {
            self.requested = Some(rev);
            let request = self.request(project);
            let worker = self
                .worker
                .get_or_insert_with(|| Preview::new(ui.ctx().clone()));
            worker.cancel(rev);
            self.failure = request.and_then(|req| worker.start(rev, req)).err();
        }
        if let Some((result, _)) = self.worker.as_ref().and_then(|w| w.poll(rev)) {
            self.failure = result
                .and_then(|geometry| {
                    self.view.replace(
                        frame.wgpu_render_state().ok_or("GPU unavailable.")?,
                        geometry,
                    )?;
                    self.displayed = Some(rev);
                    Ok(())
                })
                .err();
        }
    }

    fn cell(plan: &Layout, [x, y, _]: [f64; 3]) -> Option<(Region, u8, u8)> {
        let [w, d] = plan.area();
        plan.regions().into_iter().find_map(|r| {
            let [col, row] = r.pick([x + w / 2., d / 2. - y])?;
            Some((r, col, row))
        })
    }
    pub(super) fn pick_cell(&mut self, plan: &mut Layout, point: [f64; 3]) -> Result<(), String> {
        if let Some((r, x, y)) = Self::cell(plan, point) {
            self.choose(plan, r.section, x, y)?;
        }
        Ok(())
    }
    pub(crate) fn test_position(&self, p: &Project) -> Option<egui::Pos2> {
        let plan = self.plan(p);
        let [w, d] = plan.area();
        self.view.project_point([105. - w / 2., d / 2. - 105., 0.])
    }
    pub(crate) fn resized_fixture(&self, p: &Project) -> bool {
        self.plan(p)
            .tiles
            .first()
            .is_some_and(|t| t.span() == [4, 2])
    }
    pub(crate) fn test_selected(&self, p: &Project) -> bool {
        self.selected
            .and_then(|i| self.plan(p).tiles.get(i))
            .is_some_and(|t| (t.x, t.y) == (2, 2))
    }
    pub(super) fn highlight(&self, ui: &Ui, project: &Project) {
        let plan = self.plan(project);
        let [w, d] = plan.area();
        let z = if self.interior {
            project.rugged.as_ref().map_or(0., |c| c.bin_origin_z())
        } else {
            0.
        };
        let draw = |[x, y, a, b]: [f64; 4], height: f64, c: Color32| {
            let points = [[x, y], [x + a, y], [x + a, y + b], [x, y + b]]
                .into_iter()
                .map(|[u, v]| {
                    self.view
                        .project_point([u - w / 2., d / 2. - v, height + z])
                })
                .collect::<Option<Vec<_>>>();
            if let Some(points) = points {
                ui.painter().add(egui::Shape::convex_polygon(
                    points,
                    c.gamma_multiply(0.14),
                    Stroke::new(2., c),
                ));
            }
        };
        let tile = |r: Region, t: &Tile, c| {
            if let (Some(mask), Some(h)) = (t.bin.shape, t.bin.hf) {
                for cell in crate::hf::shape::cells(h.case, mask) {
                    draw(cell.rect, h.height, c);
                }
                return;
            }
            draw(
                r.rect(t),
                t.bin
                    .hf
                    .map_or(f64::from(t.bin.height) * 7. + 3.74, |hf| hf.height),
                c,
            )
        };
        if let (Some(mask), Some(case)) = (self.footprint, plan.case) {
            for cell in crate::hf::shape::cells(case, mask) {
                draw(
                    cell.rect,
                    case.preset().height,
                    Color32::from_rgb(117, 255, 202),
                );
            }
            return;
        }
        if let Some(t) = self.selected.and_then(|i| plan.tiles.get(i))
            && let Some(r) = plan.regions().into_iter().find(|r| r.section == t.section)
        {
            tile(r, t, Color32::from_rgb(117, 255, 202));
        }
        if self.resize.is_some() {
            return;
        }
        if let Some(hit) = self.view.hovered_surface()
            && let Some((r, x, y)) = Self::cell(plan, hit.point)
        {
            if x > 0 && y > 0 && plan.reserved_cells.contains(&[(x - 1) / 2, (y - 1) / 2]) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                return;
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if self.moving {
                let mut trial = plan.clone();
                if let Some(i) = self.selected.filter(|i| *i < plan.tiles.len())
                    && let Some([a, b]) = self.move_snap(plan, Some(i), (r.section, x, y))
                    && self.move_to(&mut trial, i, (r.section, a, b)).is_ok()
                {
                    tile(r, &trial.tiles[i], Color32::WHITE);
                } else {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                }
            } else if let Some(t) = plan.tiles.iter().find(|t| t.covers(r.section, x, y)) {
                tile(r, t, Color32::WHITE);
            } else {
                let Some([x, y]) = self.snap(plan, r.section, x, y) else {
                    return;
                };
                let [w, d] = self.steps(plan, r.section);
                let [a, b] = r.pitch.map(|n| n / 2.);
                draw(
                    [
                        r.origin[0] + a * (f64::from(x) - 1.),
                        r.origin[1] + b * (f64::from(y) - 1.),
                        a * f64::from(w),
                        b * f64::from(d),
                    ],
                    0.,
                    Color32::WHITE,
                );
            }
        }
    }
    pub(super) fn steps(&self, p: &Layout, section: Section) -> [u8; 2] {
        if p.case.is_none() {
            p.grid_steps()
        } else if self.hf_pairs && p.case.is_some_and(Case::offers_half_depth) {
            section.orient([2, 1])
        } else {
            [2, 2]
        }
    }
    pub(super) fn snap(&self, p: &Layout, section: Section, x: u8, y: u8) -> Option<[u8; 2]> {
        let steps = self.steps(p, section);
        let mut start = [x, y];
        for axis in 0..2 {
            if steps[axis] == 2 {
                let n = start[axis];
                if n == 0 || (p.case.is_none() && n > 2 * p.grid()[axis]) {
                    return None;
                }
                start[axis] = n - (n - 1) % 2;
            }
        }
        Some(start)
    }

    // Pair only a new half-depth HF bin. Leave imported halves, explicit
    // duplicates, moves and edits independent.
    pub(super) fn place(&self, plan: &mut Layout, tile: Tile) -> Result<usize, String> {
        if plan.case.is_some_and(Case::offers_half_depth) && tile.bin.half_units() == [2, 1] {
            let start = tile.start().map(|n| n - (n - 1) % 2);
            let section = tile.section;
            let [x, y] = start;
            if !plan
                .tiles
                .iter()
                .any(|t| (x..=x + 1).any(|a| (y..=y + 1).any(|b| t.covers(section, a, b))))
            {
                return plan.add_hf_pair(tile, Some((section, start)));
            }
        }
        let index = plan.tiles.len();
        plan.tiles.push(tile);
        if let Err(e) = plan.validate() {
            plan.tiles.pop();
            return Err(e);
        }
        Ok(index)
    }
    pub(super) fn draw_tile(p: &Layout, section: Section, start: [u8; 2], span: [u8; 2]) -> Tile {
        let [w, d] = section.orient(span);
        let mut bin = p.new_bin(w.div_ceil(2), d.div_ceil(2));
        bin.set_half_units([w, d]);
        let mut tile = Tile {
            section,
            ..Tile::new(0, 0, bin)
        };
        tile.set_start(start);
        tile
    }
    pub(super) fn choose(
        &mut self,
        p: &mut Layout,
        section: Section,
        x: u8,
        y: u8,
    ) -> Result<(), String> {
        if self.reserving && p.case.is_none() && !self.interior {
            let [cols, rows] = p.grid();
            if x == 0 || y == 0 || x > 2 * cols || y > 2 * rows {
                return Err("Select a whole cell inside the grid.".into());
            }
            let cell = [(x - 1) / 2, (y - 1) / 2];
            if !p.reserved_cells.remove(&cell) {
                p.reserved_cells.insert(cell);
                if let Err(e) = p.validate() {
                    p.reserved_cells.remove(&cell);
                    return Err(e);
                }
            }
            return Ok(());
        }
        if let Some(mask) = &mut self.footprint
            && p.case.is_some()
        {
            if x == 0 || y == 0 {
                return Ok(());
            }
            let cell = crate::hf::shape::bit(section, (x - 1) / 2, (y - 1) / 2);
            if p.blocked(self.selected.filter(|_| self.bin_panel)) & cell != 0 {
                return Err("A bin already occupies this cell.".into());
            }
            *mask ^= cell;
            return Ok(());
        }
        if self.moving {
            let i = self
                .selected
                .filter(|i| *i < p.tiles.len())
                .ok_or("Select a bin to move.")?;
            let [x, y] = self
                .move_snap(p, Some(i), (section, x, y))
                .ok_or_else(|| p.edge_hint(x, y))?;
            self.move_to(p, i, (section, x, y))?;
            self.moving = false;
        } else if let Some(i) = p.tiles.iter().position(|t| t.covers(section, x, y)) {
            self.selected = Some(i);
        } else {
            let start = self
                .snap(p, section, x, y)
                .ok_or_else(|| p.edge_hint(x, y))?;
            let tile = Self::draw_tile(p, section, start, self.steps(p, section));
            self.selected = Some(self.place(p, tile)?);
        }
        self.reveal_editor = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_follows_the_long_axis() {
        for (w, h) in [(900., 450.), (450., 900.)] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(w, h))
                .build_ui(|ui| {
                    let (Some(a), Some(b)) = Split::default().panes(ui, Mode::Split) else {
                        panic!()
                    };
                    assert_eq!(a.size(), b.size());
                    assert!(!a.intersects(b));
                    assert_eq!(a.right() < b.left(), w > h);
                });
            harness.run();
        }
    }

    #[test]
    fn pick_respects_half_edges_and_move_rejects_overlap() {
        let mut p = Layout {
            width: 147.,
            depth: 105.,
            half_edges: [true, false, false, true],
            ..Default::default()
        };
        let mut planner = Planner::default();
        assert!(
            planner
                .pick_cell(&mut p, [-70., 50., 0.])
                .unwrap_err()
                .contains("Half grid X and Y")
        );
        assert!(p.tiles.is_empty());
        planner.pick_cell(&mut p, [-30., 10., 0.]).unwrap();
        planner.pick_cell(&mut p, [10., 10., 0.]).unwrap();
        assert_eq!(p.tiles.len(), 2);
        planner.pick_cell(&mut p, [-30., 10., 0.]).unwrap();
        assert_eq!(planner.selected, Some(0));
        planner.moving = true;
        let old = p.clone();
        assert!(planner.pick_cell(&mut p, [10., 10., 0.]).is_err());
        assert_eq!(p, old);
        planner.pick_cell(&mut p, [55., -30., 0.]).unwrap();
        assert_eq!((p.tiles[0].x, p.tiles[0].y), (2, 1));
        assert!(!planner.moving);
    }

    #[test]
    fn half_snap_hits_each_edge_and_rejects_occupied_destination() {
        let mut p = Layout {
            width: 84.,
            depth: 84.,
            half_edges: [true; 4],
            ..Default::default()
        };
        p.half_grid = [true; 2];
        let mut planner = Planner::default();
        for point in [
            [-32., 32., 0.],
            [32., 32., 0.],
            [-32., -32., 0.],
            [32., -32., 0.],
        ] {
            planner.pick_cell(&mut p, point).unwrap();
        }
        assert_eq!(p.tiles.len(), 4);
        assert_eq!(p.regions()[0].rect(&p.tiles[0]), [0., 0., 21., 21.]);
        assert_eq!(p.regions()[0].rect(&p.tiles[3]), [63., 63., 21., 21.]);
        let before = p.clone();
        planner.moving = true;
        assert!(planner.pick_cell(&mut p, [-32., 32., 0.]).is_err());
        assert_eq!(before, p);
        planner.pick_cell(&mut p, [10., -10., 0.]).unwrap();
        assert_eq!(p.regions()[0].rect(&p.tiles[3]), [42., 42., 21., 21.]);
        p.half_grid = [false; 2];
        planner.pick_cell(&mut p, [-32., 32., 0.]).unwrap();
        assert_eq!(planner.selected, Some(0));
        p.half_edges[3] = false;
        assert!(p.validate().is_err());
    }

    #[test]
    fn pick_handle_sections_but_ignore_handle() {
        let mut p = Layout::for_case(Case::Medium);
        let mut planner = Planner::default();
        planner.pick_cell(&mut p, [0., -120., 0.]).unwrap();
        assert!(p.tiles.is_empty());
        planner.pick_cell(&mut p, [-170., -120., 0.]).unwrap();
        assert_eq!(p.tiles[0].section, Section::Left);
        planner.moving = true;
        planner.pick_cell(&mut p, [170., -120., 0.]).unwrap();
        assert_eq!(p.tiles[0].section, Section::Right);
    }

    #[test]
    fn empty_interior_requests_open_case() {
        let d = crate::cases::Design::default();
        let project = Project {
            interior: Some(d.blank_plan()),
            rugged: Some(d),
            ..Default::default()
        };
        let req = Planner::interior().request(&project).unwrap();
        assert!(matches!(
            req,
            Request::Case(_, crate::cases::Part::Open, 120, true, Some(_))
        ));
    }
}

#[test]
fn a_reserved_cell_blocks_half_bins_and_survives_switching_drawers() {
    use crate::project::{self, cabinet::Action};
    let mut p = Layout {
        width: 105.,
        depth: 84.,
        half_edges: [false, false, false, true],
        ..Default::default()
    };
    let mut planner = Planner {
        reserving: true,
        ..Default::default()
    };
    assert!(planner.choose(&mut p, Section::Main, 0, 1).is_err());
    planner.choose(&mut p, Section::Main, 2, 2).unwrap();
    assert_eq!(p.capacity(), 4.);
    let mut t = Tile::new(0, 0, p.new_bin(1, 1));
    t.bin.half = [true, true];
    t.set_start([2, 2]);
    let mut trial = p.clone();
    trial.tiles.push(t);
    assert!(trial.validate().is_err());
    p.add(Tile::new(0, 0, p.new_bin(1, 1))).unwrap();
    assert_eq!(p.tiles[0].start(), [3, 1]);
    assert!(planner.choose(&mut p, Section::Main, 3, 1).is_err());
    assert!(p.proposals().is_empty());
    assert!(p.check_plate_borders().is_err());
    p.tiles[0].bin.finish.label = crate::bin::Label::Snap;
    p.tiles[0].attach(crate::labels::Label::sample(), None);
    let mut h = project::History::default();
    h.set_layout(p.clone()).unwrap();
    h.drawer(Action::New, "Top drawer").unwrap();
    let doc = customizer_runtime::Document::from_files(
        "part.scad",
        [("part.scad".into(), b"cube(2);".to_vec())].into(),
    )
    .unwrap();
    h.put_model(project::models::Model::new(&doc, &Default::default(), None).unwrap())
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drawers.mwb");
    project::save(&path, h.project()).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(data["version"], 26);
    h.load(project::open(&path).unwrap());
    h.drawer(Action::Switch, "Drawer 1").unwrap();
    assert_eq!(h.project().layout, p);
    planner.choose(&mut p, Section::Main, 1, 1).unwrap();
    h.set_layout(p).unwrap();
    h.undo();
    assert!(h.project().layout.reserved_cells.contains(&[0, 0]));
}
