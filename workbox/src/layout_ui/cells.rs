use super::*;
use crate::hf::shape;
use std::collections::BTreeSet;

/// A draft uses the coordinates of the entire board. Trim only when applying,
/// so adding a cell above or to the left never moves the existing footprint.
#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Cells {
    pub hf: u64,
    grid: BTreeSet<[u8; 2]>,
}

impl From<u64> for Cells {
    fn from(hf: u64) -> Self {
        Self {
            hf,
            ..Default::default()
        }
    }
}

impl Cells {
    pub fn for_tile(t: &Tile) -> Result<Self, String> {
        if let Some(mask) = t.bin.shape {
            return Ok(mask.into());
        }
        let mut cells = Self::default();
        let [left, top] = t.start();
        let [w, d] = t.span();
        if t.bin.hf.is_some() && (t.offset.contains(&true) || t.bin.half.contains(&true)) {
            return Err(
                "HF custom bins use whole cells. Resize and align this bin to whole cells first."
                    .into(),
            );
        }
        for y in top..top + d {
            for x in left..left + w {
                if t.bin.hf.is_some() {
                    cells.hf |= shape::bit(t.section, (x - 1) / 2, (y - 1) / 2);
                } else if t.contains(x, y) {
                    cells.grid.insert([x, y]);
                }
            }
        }
        Ok(cells)
    }

    pub fn area(&self) -> f64 {
        f64::from(self.hf.count_ones()) + self.grid.len() as f64 / 4.
    }

    pub fn rectangles(&self, p: &Layout) -> Vec<[f64; 4]> {
        if let Some(case) = p.case {
            return shape::cells(case, self.hf)
                .into_iter()
                .map(|c| c.rect)
                .collect();
        }
        let origin = p.regions()[0].origin;
        // Paint one patch per visible grid cell, retaining partial cells when
        // a half-grid design is reopened with one or both axes turned off.
        let [dx, dy] = p.grid_steps();
        let anchor = |v: u8, step: u8| {
            if v == 0 || step == 1 {
                v
            } else {
                v - (v - 1) % 2
            }
        };
        self.grid
            .iter()
            .filter_map(|&[x, y]| {
                let a = anchor(x, dx);
                let b = anchor(y, dy);
                let whole = a > 0
                    && b > 0
                    && (a..a + dx).all(|i| (b..b + dy).all(|j| self.grid.contains(&[i, j])));
                if whole && [x, y] != [a, b] {
                    return None;
                }
                let [w, d] = if whole { [dx, dy] } else { [1, 1] };
                Some([
                    origin[0] + (f64::from(x) - 1.) * 21.,
                    origin[1] + (f64::from(y) - 1.) * 21.,
                    21. * f64::from(w),
                    21. * f64::from(d),
                ])
            })
            .collect()
    }

    /// Cancel shared edges, including partial overlaps where HF pitches meet.
    pub fn outline(rects: &[[f64; 4]]) -> Vec<[[f64; 2]; 2]> {
        let mut lines = std::collections::BTreeMap::new();
        for &[x, y, w, d] in rects {
            for (vertical, fixed, lo, hi) in [
                (true, x, y, y + d),
                (true, x + w, y, y + d),
                (false, y, x, x + w),
                (false, y + d, x, x + w),
            ] {
                let key = (vertical, (fixed * 1000.).round() as i32);
                let ends = lines.entry(key).or_insert_with(Vec::new);
                ends.extend([lo, hi]);
            }
        }
        let mut edges = Vec::new();
        for ((vertical, fixed), mut ends) in lines {
            let v = f64::from(fixed) / 1000.;
            ends.sort_by(f64::total_cmp);
            for &[a, b] in ends.as_chunks::<2>().0 {
                if b - a > 0.001 {
                    edges.push(if vertical {
                        [[v, a], [v, b]]
                    } else {
                        [[a, v], [b, v]]
                    });
                }
            }
        }
        edges
    }

    pub fn has(&self, at: (Section, u8, u8)) -> bool {
        self.grid.contains(&[at.1, at.2]) || self.hf & gestures::bit(at) != 0
    }

    /// Prepare a replacement without modifying the original tile or its labels.
    pub fn tile(&self, p: &Layout, original: Option<&Tile>) -> Result<Tile, String> {
        if let Some(t) = original
            && *self == Self::for_tile(t)?
        {
            return Ok(t.clone());
        }
        if let Some(case) = p.case {
            let mut tile = shape::tile(case, self.hf);
            if let Some(t) = original {
                if let Some(message) = t.bin.shape_limit() {
                    return Err(message.into());
                }
                tile.name.clone_from(&t.name);
                tile.labels.clone_from(&t.labels);
            }
            return Ok(tile);
        }
        if self.grid.is_empty() {
            return Err("Select at least one cell.".into());
        }
        let lo = [0, 1].map(|i| self.grid.iter().map(|c| c[i]).min().unwrap());
        let [w, d] = [0, 1].map(|i| self.grid.iter().map(|c| c[i]).max().unwrap() - lo[i] + 1);
        if w > 14 || d > 14 {
            return Err("Keep this bin within 7 × 7 cells.".into());
        }
        let mut tile = original
            .cloned()
            .unwrap_or_else(|| Tile::new(0, 0, p.new_bin(1, 1)));
        tile.set_start(lo);
        tile.bin.set_half_units([w, d]);
        tile.bin.grid_shape.clear();
        if self.grid.len() != usize::from(w * d) {
            tile.bin.grid_shape.resize(usize::from(d), 0);
            for &[x, y] in &self.grid {
                tile.bin.grid_shape[usize::from(y - lo[1])] |= 1 << (x - lo[0]);
            }
        }
        Ok(tile)
    }
}

impl Planner {
    pub(super) fn draft_panel(&mut self, ui: &mut Ui, p: &mut Layout) {
        crate::shell::section(
            ui,
            if self.bin_panel {
                "Edit cells"
            } else {
                "Custom bin"
            },
        );
        let index = self.selected.filter(|_| self.bin_panel);
        if let Some(t) = index.and_then(|i| p.tiles.get(i)) {
            let b = &t.bin;
            if let Some(message) = b.shape_limit() {
                ui.colored_label(ui.visuals().warn_fg_color, message);
                if b.hf.is_none() {
                    ui.small("You can still resize the bin as a rectangle.");
                }
            }
        }
        ui.label("Drag from an empty cell to add cells. Drag from a filled cell to erase. Join cells along an edge.");
        if let Some(case) = p.case {
            let original = index
                .and_then(|i| p.tiles.get(i))
                .and_then(|t| Cells::for_tile(t).ok())
                .map(|c| c.hf);
            if let Some(mask) = self.hf_picker(ui, case, original, p.blocked(index)) {
                self.footprint = Some(mask.into());
                self.placement_error = self.apply_cells(p, mask.into()).err();
            }
        } else {
            ui.small("Use Half grid X or Y to edit in 21 mm steps. Apply the footprint to keep your changes.");
        }
    }

    pub(super) fn paint_cell(
        &mut self,
        p: &Layout,
        at: (Section, u8, u8),
        add: bool,
    ) -> Result<(), String> {
        let skip = self.selected.filter(|_| self.bin_panel);
        let (s, x, y) = at;
        if p.case.is_some() {
            let b = gestures::bit(at);
            if !add && !self.footprint.as_ref().is_some_and(|cells| cells.has(at)) {
                return Ok(());
            }
            if b == 0 || p.blocked(skip) & b != 0 {
                return Err("A bin already occupies this cell.".into());
            }
            let cells = self.footprint.as_mut().unwrap();
            if add {
                cells.hf |= b;
            } else {
                cells.hf &= !b;
            }
            return Ok(());
        }
        let [a, b] = self.snap(p, s, x, y).ok_or_else(|| p.edge_hint(x, y))?;
        let [dx, dy] = p.grid_steps();
        let points = (a..a + dx).flat_map(|u| (b..b + dy).map(move |v| [u, v]));
        if add {
            for [u, v] in points.clone() {
                if u > 0 && v > 0 && p.reserved_cells.contains(&[(u - 1) / 2, (v - 1) / 2]) {
                    return Err("Choose a cell outside the blocked area.".into());
                }
                if p.tiles
                    .iter()
                    .enumerate()
                    .any(|(i, t)| Some(i) != skip && t.covers(s, u, v))
                {
                    return Err("A bin already occupies this cell.".into());
                }
            }
        }
        let cells = self.footprint.as_mut().unwrap();
        for pt in points {
            if add {
                cells.grid.insert(pt);
            } else {
                cells.grid.remove(&pt);
            }
        }
        Ok(())
    }

    pub(super) fn hf_picker(
        &mut self,
        ui: &mut Ui,
        case: Case,
        original: Option<u64>,
        blocked: u64,
    ) -> Option<u64> {
        let mut mask = self.footprint.as_ref().map(|c| c.hf);
        let action = crate::sidebar::hf_picker::draw(ui, case, original, blocked, &mut mask);
        self.footprint = mask.map(Cells::from);
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perimeter_omits_shared_edges_even_across_a_partial_seam() {
        let outline = Cells::outline(&[[0., 0., 42., 42.], [42., 0., 21., 21.]]);
        let length: f64 = outline
            .iter()
            .map(|[[x, y], [u, v]]| (x - u).abs() + (y - v).abs())
            .sum();
        assert_eq!(length, 210.);
        assert!(outline.contains(&[[42., 21.], [42., 42.]]));
    }

    #[test]
    fn half_grid_extension_reanchors_and_respects_neighbour() {
        let mut p = Layout {
            half_grid: [true, false],
            ..Default::default()
        };
        p.tiles.push(Tile::new(1, 1, p.new_bin(1, 2)));
        p.tiles.push(Tile::new(0, 2, p.new_bin(1, 1)));
        let mut pl = Planner {
            selected: Some(0),
            bin_panel: true,
            footprint: Some(Cells::for_tile(&p.tiles[0]).unwrap()),
            ..Default::default()
        };
        pl.choose(&mut p, Section::Main, 2, 3).unwrap();
        assert!(pl.choose(&mut p, Section::Main, 2, 5).is_err());
        let t = pl
            .footprint
            .as_ref()
            .unwrap()
            .tile(&p, Some(&p.tiles[0]))
            .unwrap();
        assert_eq!(t.start(), [2, 3]);
        assert_eq!(t.bin.grid_shape, [7, 7, 6, 6]);
        p.tiles[0] = t;
        p.validate().unwrap();
        assert!(p.tiles[0].placed_bin().half_pitch);
        assert_eq!(p.used_cells(), 3.5);
        for (_, q) in p.proposals() {
            q.validate().unwrap();
        }
    }

    #[test]
    fn hf_rotated_and_incompatible_bins() {
        let p = Layout::for_case(Case::Large);
        let mut t = Tile::new(0, 0, p.new_bin(2, 1));
        t.section = Section::Left;
        let mask = Cells::for_tile(&t).unwrap();
        assert_eq!(mask.hf, 5 << 40);
        assert_eq!(mask.tile(&p, Some(&t)).unwrap(), t);
        t.bin.columns = 2;
        assert_eq!(mask.tile(&p, Some(&t)).unwrap(), t);
        let extra = Cells::from(7 << 40);
        assert!(extra.tile(&p, Some(&t)).is_err());
        t.bin.half[1] = true;
        assert!(Cells::for_tile(&t).is_err());
    }

    #[test]
    fn click_3d_arms_and_fit_a_real_bin_inside_the_notch() {
        for mut plan in [Layout::default(), Layout::for_case(Case::Large)] {
            let mut pl = Planner {
                footprint: Some(Cells::default()),
                ..Default::default()
            };
            for (x, y) in [(1, 1), (3, 1), (1, 3)] {
                pl.choose(&mut plan, Section::Main, x, y).unwrap();
            }
            plan.tiles
                .push(pl.footprint.take().unwrap().tile(&plan, None).unwrap());
            if plan.case.is_none() {
                plan.width = 84.;
                plan.depth = 84.;
            }
            if plan.case.is_none() {
                plan.add(Tile::new(0, 0, plan.new_bin(1, 1))).unwrap();
            } else {
                plan.tiles.push(Tile::new(1, 1, plan.new_bin(1, 1)));
            }
            plan.validate().unwrap();
            assert_eq!(plan.tiles[1].start(), [3, 3]);
            let r = plan.regions()[0];
            let [w, d] = plan.area();
            for (x, y, i) in [(1., 1., 1), (1., 0., 0), (1., 1., 1), (0., 1., 0)] {
                let point = [
                    r.origin[0] + (x + 0.5) * r.pitch[0] - w / 2.,
                    d / 2. - r.origin[1] - (y + 0.5) * r.pitch[1],
                    5.,
                ];
                pl.pick_cell(&mut plan, point).unwrap();
                assert_eq!(pl.selected, Some(i));
                assert_eq!(plan.tiles.len(), 2);
            }
            if plan.case.is_none() {
                plan.half_grid = [true, true];
                plan.tiles[1].set_start([2, 3]);
                assert!(plan.validate().is_err());
            }
        }
    }

    #[test]
    fn only_non_rectangular_connected_shapes_use_row_masks() {
        let mut p = Layout::default();
        let mut pl = Planner {
            footprint: Some(Cells::default()),
            ..Default::default()
        };
        for (x, y) in [(1, 1), (3, 3)] {
            pl.choose(&mut p, Section::Main, x, y).unwrap();
        }
        let tile = pl.footprint.as_ref().unwrap().tile(&p, None).unwrap();
        assert!(tile.bin.validate().is_err());
        for (x, y) in [(1, 3), (3, 1)] {
            pl.choose(&mut p, Section::Main, x, y).unwrap();
        }
        let mut tile = pl.footprint.as_ref().unwrap().tile(&p, None).unwrap();
        assert!(tile.bin.rectangular());
        tile.bin.grid_shape = vec![15; 4];
        assert!(tile.bin.validate().is_err());
    }
}
