//! Select connected sharp edges on the original solid while displaying a draft.
use super::*;
use egui::{Color32, Pos2, Rect};
use glam::{DMat4, DVec3 as V};
use scad_engine::PickedEdge;
use std::collections::{HashMap, HashSet};

pub(super) fn curves(mesh: &Mesh) -> Vec<PickedEdge> {
    let segments = edges(mesh, Style::Outlines);
    let mut neighbors = HashMap::<u32, Vec<u32>>::new();
    let mut remaining = HashSet::new();
    for &[a, b] in &segments {
        neighbors.entry(a).or_default().push(b);
        neighbors.entry(b).or_default().push(a);
        remaining.insert([a, b]);
    }
    let mut adjacent = HashMap::new();
    for (i, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        if !visible(mesh, i) {
            continue;
        }
        for [x, y, z] in [[a, b, c], [b, c, a], [c, a, b]] {
            let key = [x.min(y), x.max(y)];
            if remaining.contains(&key) {
                adjacent.entry(key).or_insert_with(Vec::new).push((i, z));
            }
        }
    }
    let point = |i: u32| V::from(mesh.vertices[i as usize]);
    let mut result = Vec::new();
    for [a, b] in segments {
        if !remaining.remove(&[a, b]) {
            continue;
        }
        let convex = match adjacent[&[a, b]].as_slice() {
            [(first, _), (_, other)] => V::from(face_normal(mesh, *first)).dot(point(*other) - point(a)) < 0.,
            _ => true,
        };
        let mut follow = |mut prev, mut at| {
            let mut path = vec![mesh.vertices[at as usize]];
            while let &[x, y] = neighbors[&at].as_slice() {
                let next = if x == prev { y } else { x };
                if (point(at) - point(prev)).normalize_or_zero().dot((point(next) - point(at)).normalize_or_zero())
                    < 35f64.to_radians().cos()
                    || !remaining.remove(&[at.min(next), at.max(next)])
                {
                    break;
                }
                path.push(mesh.vertices[next as usize]);
                (prev, at) = (at, next);
            }
            path
        };
        let mut points = follow(b, a);
        points.reverse();
        points.extend(follow(a, b));
        result.push(PickedEdge { points, convex });
    }
    result
}

struct Screen {
    matrix: DMat4,
    rect: Rect,
}
impl Screen {
    fn project(&self, point: [f64; 3]) -> Option<(Pos2, f64)> {
        let p = self.matrix.project_point3(point.into());
        if !(0.0..=1.0).contains(&p.z) {
            return None;
        }
        Some((
            self.rect.center() + egui::vec2(p.x as f32 * self.rect.width(), -p.y as f32 * self.rect.height()) * 0.5,
            p.z,
        ))
    }
    fn closest(&self, all: &[PickedEdge], pos: Pos2, visible: impl Fn(Pos2, f64) -> bool) -> Option<usize> {
        let mut found = Vec::new();
        for (index, curve) in all.iter().enumerate() {
            for pair in curve.points.windows(2) {
                let (Some((a, za)), Some((b, zb))) = (self.project(pair[0]), self.project(pair[1])) else { continue };
                let d = b - a;
                let t = ((pos - a).dot(d) / d.length_sq().max(1e-10)).clamp(0., 1.);
                let at = a + d * t;
                let z = za + (zb - za) * f64::from(t);
                let dist = pos.distance(at);
                if dist <= 8. {
                    found.push((dist, z, index, at));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut checks = 0;
        while !found.is_empty() && checks < 30 {
            let end = found.partition_point(|v| v.0 < found[0].0 + 1.5);
            found[..end].sort_by(|a, b| a.1.total_cmp(&b.1));
            for (_, z, index, at) in found.drain(..end).take(10) {
                if visible(at, z) {
                    return Some(index);
                }
                checks += 1;
            }
        }
        None
    }
}

#[derive(Default)]
pub struct EdgeSelection {
    all: Option<Vec<PickedEdge>>,
    source: std::sync::Weak<Geometry>,
    chosen: Vec<usize>,
    changed: bool,
    preview: Option<Surface>,
}
impl EdgeSelection {
    pub fn picks(&self) -> impl Iterator<Item = &PickedEdge> {
        self.chosen.iter().filter_map(|i| self.all.as_ref()?.get(*i))
    }
    pub fn clear_preview(&mut self) {
        self.preview = None;
    }
    pub fn preview(&mut self, gpu: &RenderState, geometry: Arc<Geometry>) -> Result<(), &'static str> {
        let mut draft = SolidView::default();
        draft.replace_model(gpu, geometry)?;
        self.preview = draft.surface;
        Ok(())
    }
}
impl Overlay for EdgeSelection {
    fn paint(&mut self, ui: &Ui, response: &egui::Response, surface: &Surface, camera: &mut Camera, size: [u32; 2]) {
        let Geometry::Solid(mesh) = &*surface.geometry else { return };
        if !self.source.ptr_eq(&Arc::downgrade(&surface.geometry)) {
            *self =
                Self { source: Arc::downgrade(&surface.geometry), changed: self.all.is_some(), ..Default::default() };
        }
        let all = self.all.get_or_insert_with(|| curves(mesh));
        let rect = response.rect;
        let screen = Screen { matrix: DMat4::from_cols_array_2d(&camera.matrix(size).unwrap()), rect };
        let hover = response.hover_pos().and_then(|pos| {
            screen.closest(all, pos, |at, z| {
                let pixel = (at - rect.min) * ui.ctx().pixels_per_point();
                if let Some(hit) = surface.pick(*camera, [pixel.x.into(), pixel.y.into()], size)
                    && let Some((_, depth)) = screen.project(hit.point)
                    && depth + 1e-5 < z
                {
                    return false;
                }
                true
            })
        });
        if let Some(i) = hover
            && response.clicked_by(PointerButton::Primary)
        {
            if let Some(at) = self.chosen.iter().position(|&j| j == i) {
                self.chosen.remove(at);
            } else {
                self.chosen.push(i);
            }
            self.changed = true;
            ui.ctx().request_repaint();
        }
        // Like the standalone tool, show the entire selected curve over the draft.
        let painter = ui.painter_at(rect);
        for &i in self.chosen.iter().chain(hover.iter()) {
            let color =
                if Some(i) == hover { Color32::from_rgb(255, 187, 45) } else { Color32::from_rgb(45, 156, 255) };
            for pair in all[i].points.windows(2) {
                if let (Some((a, _)), Some((b, _))) = (screen.project(pair[0]), screen.project(pair[1])) {
                    painter.line_segment([a, b], (3., color));
                }
            }
        }
    }
    fn draft(&mut self) -> Option<&mut Surface> {
        self.preview.as_mut()
    }
}
impl SolidView {
    pub fn choose_edges(&mut self, ui: &mut Ui, tool: &mut EdgeSelection) -> bool {
        self.draw(ui, false, false, Some(tool));
        std::mem::take(&mut tool.changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model(text: &str) -> Vec<PickedEdge> {
        let mut files = scad_engine::MemoryFiles::default();
        files.insert("a.scad", text.as_bytes());
        let outcome = scad_engine::Engine::default().render(&scad_engine::Job {
            path: "a.scad",
            files: &files,
            overrides: &[],
            options: Default::default(),
            cancelled: &|| false,
        });
        let Geometry::Solid(mesh) = outcome.rendered.geometry.as_deref().unwrap() else { panic!() };
        curves(mesh)
    }
    #[test]
    fn corners_split_edges_but_circular_rims_stay_closed() {
        let edges = model("cube(10);");
        assert_eq!(edges.len(), 12);
        assert!(edges.iter().all(|e| e.convex && e.points.len() == 2));
        let rims = model("difference(){ cylinder(h=5,r=10,$fn=32); translate([0,0,2]) cylinder(h=5,r=5,$fn=32); }");
        assert_eq!(rims.len(), 4);
        assert!(rims.iter().all(|e| e.points.first() == e.points.last()));
        assert_eq!(rims.iter().filter(|e| !e.convex).count(), 1);
    }
}
