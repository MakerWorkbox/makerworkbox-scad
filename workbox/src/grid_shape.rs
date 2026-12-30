use super::Bin;

impl Bin {
    pub fn rectangular(&self) -> bool {
        self.shape.is_none() && self.grid_shape.is_empty()
    }

    pub fn grid_area(&self) -> f64 {
        self.grid_shape.iter().map(|r| r.count_ones()).sum::<u32>() as f64 / 4.
    }

    pub fn grid_bit(&self, x: u8, y: u8) -> bool {
        self.grid_shape.is_empty()
            || (x < 16
                && self
                    .grid_shape
                    .get(y as usize)
                    .is_some_and(|r| r & (1 << x) != 0))
    }

    pub(super) fn rotate_grid_shape(&mut self) {
        if self.grid_shape.is_empty() {
            return;
        }
        let [w, d] = self.half_units();
        let mut rows = vec![0; w as usize];
        for x in 0..w {
            for y in 0..d {
                if self.grid_bit(x, y) {
                    rows[x as usize] |= 1 << (d - 1 - y);
                }
            }
        }
        self.grid_shape = rows;
    }

    pub fn shape_limit(&self) -> Option<&'static str> {
        if self.shape.is_some() {
            return None;
        }
        if self.columns != 1 || self.rows != 1 {
            return Some("Set Columns and Rows to 1 before making a custom shape.");
        }
        if self.tools.is_some() {
            return Some("Remove pockets before making a custom shape.");
        }
        if self.scoop {
            return Some("Turn off the scoop before making a custom shape.");
        }
        if self.magnets || self.screws {
            return Some("Turn off magnets and screws before making a custom shape.");
        }
        if self.finish != Default::default() {
            return Some("Use a standard rim without label holders or shelves for a custom shape.");
        }
        if let Some(h) = self.hf
            && self
                != &(Self {
                    width: self.width,
                    depth: self.depth,
                    ..h.case.bin()
                })
        {
            return Some(
                "Use standard HF dimensions, walls and floor without a scoop for a custom shape.",
            );
        }
        None
    }

    pub(super) fn validate_grid_shape(&self) -> Result<(), String> {
        if self.hf.is_some() || self.shape.is_some() {
            return Err("Only Gridfinity bins can use a Gridfinity footprint.".into());
        }
        if let Some(message) = self.shape_limit() {
            return Err(message.into());
        }
        let [w, d] = self.half_units();
        let rows = &self.grid_shape;
        if !(1..=14).contains(&w)
            || !(1..=14).contains(&d)
            || rows.len() != usize::from(d)
            || rows.contains(&0)
            || rows.iter().copied().fold(0, |a, b| a | b) != (1 << w) - 1
        {
            return Err("Select cells within a bin up to 7 × 7 cells.".into());
        }
        if rows.iter().all(|&row| row == (1 << w) - 1) {
            return Err("Use the width and depth for a rectangular bin.".into());
        }
        // An edge-connected component must reach every bit. Corner contact is insufficient.
        let mut left = rows.clone();
        let mut stack = vec![(left[0].trailing_zeros() as u8, 0u8)];
        while let Some((x, y)) = stack.pop() {
            if x >= w || y >= d || left[y as usize] & (1 << x) == 0 {
                continue;
            }
            left[y as usize] &= !(1 << x);
            stack.extend([
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ]);
        }
        if left.iter().any(|&r| r != 0) {
            return Err("Join the selected cells along an edge to make one bin.".into());
        }
        Ok(())
    }

    pub(super) fn grid_source(&self) -> String {
        let [w, d] = self.half_units();
        let whole = !self.half_pitch
            && w % 2 == 0
            && d % 2 == 0
            && self
                .grid_shape
                .as_chunks::<2>()
                .0
                .iter()
                .all(|r| r[0] == r[1] && (r[0] & 0x5555) << 1 == r[0] & 0xaaaa);
        let step = if whole { 2 } else { 1 };
        let mut pads = Vec::new();
        for y in (0..d).step_by(step) {
            for x in (0..w).step_by(step) {
                if self.grid_bit(x, y) {
                    // Planner rows advance toward the front (-Y). Centre the complete envelope.
                    pads.push([
                        (2 * x as i32 + step as i32 - w as i32) as f64 * 10.5,
                        (d as i32 - 2 * y as i32 - step as i32) as f64 * 10.5,
                    ]);
                }
            }
        }
        format!(
            "pads={pads:?}; pitch={}; top={};\n{}",
            step * 21,
            self.height * 7,
            include_str!("../models/bins/grid-shape.scad")
        )
    }
}
