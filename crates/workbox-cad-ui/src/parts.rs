//! Part handles live in the selected call's coordinate system, including mirrored transforms.
use super::*;
use egui::{Color32, Pos2, Rect, Vec2};
use glam::{DMat3, DMat4, DVec3 as V};
use scad_engine::{Handle, Part};

#[derive(Clone)]
struct Grip {
    name: &'static str,
    value: f64,
    at: V,
    along: V,
    axis: usize,
    proportional: Vec<(&'static str, f64)>,
}
impl Grip {
    fn new(h: &Handle, axis: usize) -> Self {
        Self { name: h.name, value: h.value, at: h.at.into(), along: h.along.into(), axis, proportional: vec![] }
    }
    fn values(&self, value: f64) -> Vec<(String, f64)> {
        let tidy = |x: f64| (x * 1e6).round() / 1e6;
        if self.proportional.is_empty() {
            vec![(self.name.into(), tidy(value))]
        } else {
            self.proportional.iter().map(|&(name, v)| (name.into(), tidy(v * value / self.value))).collect()
        }
    }
}
fn grips(part: &Part, moving: bool) -> Vec<Grip> {
    if moving || part.transform == Some("rotate") {
        return (if moving { &part.moves } else { &part.sizes })
            .iter()
            .enumerate()
            .map(|(i, h)| Grip::new(h, "XYZ".find(h.name).unwrap_or(i)))
            .collect();
    }
    if part.corners.len() != 8 || part.sizes.is_empty() {
        return vec![];
    }
    let origin = V::from(part.corners[0]);
    let center = origin.lerp(part.corners[7].into(), 0.5);
    let edges = [1, 2, 4].map(|i| V::from(part.corners[i]) - origin);
    let scalar = part.sizes[0].name == "Factor";
    let sphere = part.place.name == "sphere";
    let mut rates = [V::ZERO; 3];
    let mut out = vec![];
    for h in &part.sizes {
        let axis = ["Width", "Depth", "Height"].iter().position(|&name| name == h.name).or_else(|| "XYZ".find(h.name));
        let axes = if scalar || sphere {
            0..3
        } else if matches!(h.name, "Radius" | "Diameter") {
            0..2
        } else if let Some(i) = axis {
            i..i + 1
        } else {
            let mut g = Grip::new(h, 0);
            out.push(g.clone());
            g.at -= 2. * h.value * g.along;
            g.along = -g.along;
            out.push(g);
            continue;
        };
        for i in axes {
            let mut half = edges[i] * 0.5;
            let along = if scalar {
                let basis = DMat3::from_cols(edges[0], edges[1], edges[2]);
                if basis.determinant() == 0. {
                    continue;
                }
                edges[i] * (basis.inverse() * V::from(h.along))[i]
            } else if i == 0 || axis.is_some() {
                V::from(h.along)
            } else {
                half / h.value
            };
            if !along.is_finite() {
                continue;
            }
            if along.dot(half) * h.value < 0. {
                half = -half;
            }
            rates[i] = along * h.value;
            if rates[i].dot(edges[i]) < 0. {
                rates[i] = -rates[i];
            }
            for sign in [1., -1.] {
                out.push(Grip { at: center + half * sign, along: along * sign, ..Grip::new(h, i) });
            }
        }
    }
    let full = matches!(part.transform, Some("resize" | "scale")) || part.place.name == "cube";
    let explicit: Vec<_> = part.sizes.iter().filter(|h| !part.automatic.contains(&h.name)).collect();
    if (sphere || full && (scalar || part.sizes.len() == 3))
        && let Some(first) = explicit.first()
        && first.value != 0.
    {
        for (index, at) in part.corners.iter().enumerate() {
            let diagonal =
                rates.iter().enumerate().map(|(i, v)| if index & (1 << i) == 0 { -*v } else { *v }).sum::<V>();
            out.push(Grip {
                at: (*at).into(),
                along: diagonal / first.value,
                proportional: explicit.iter().map(|h| (h.name, h.value)).collect(),
                ..Grip::new(first, 3)
            });
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Screen {
    rect: Rect,
    matrix: DMat4,
    pixel: f64,
    eye: V,
}
impl Screen {
    fn project(self, p: V) -> Pos2 {
        let q = self.matrix.project_point3(p);
        self.rect.center() + egui::vec2(q.x as f32 * self.rect.width(), -q.y as f32 * self.rect.height()) * 0.5
    }
    fn ray(self, pos: Pos2) -> (V, V) {
        let p = (pos - self.rect.center()) * 2. / self.rect.size();
        let inv = self.matrix.inverse();
        let at = |z| inv.project_point3(V::new(f64::from(p.x), -f64::from(p.y), z));
        let start = at(0.);
        (start, (at(1.) - start).normalize())
    }
    fn slide(self, g: &Grip, pos: Pos2) -> Option<f64> {
        let (start, ray) = self.ray(pos);
        let across = g.along - ray * ray.dot(g.along);
        let value = across.dot(start - g.at) / across.length_squared();
        (value.is_finite() && across.length() > 1e-4 * g.along.length()).then_some(value)
    }
}
const RADIUS: f64 = 116.;
#[derive(Clone, Copy)]
struct Ring {
    origin: V,
    n: V,
    u: V,
    v: V,
    screen: Screen,
}
impl Ring {
    fn new(g: &Grip, screen: Screen) -> Self {
        let n = g.along.normalize();
        let u = n.any_orthonormal_vector();
        Self { origin: g.at, n, u, v: n.cross(u), screen }
    }
    fn point(self, angle: f64, r: f64) -> Pos2 {
        let (s, c) = angle.sin_cos();
        self.screen.project(self.origin + (self.u * c + self.v * s) * self.screen.pixel * RADIUS * r)
    }
    fn sample(self, pos: Pos2) -> Option<(f64, f64)> {
        let (start, ray) = self.screen.ray(pos);
        if self.n.dot(self.screen.eye).abs() < 0.06 {
            let center = self.screen.project(self.origin);
            let end = self.screen.project(self.origin + self.screen.eye.cross(self.n) * self.screen.pixel);
            let d = pos - center;
            return Some((f64::from(d.dot((end - center).normalized())) * 0.5, f64::from(d.length()) / RADIUS));
        }
        let t = (self.origin - start).dot(self.n) / ray.dot(self.n);
        let v = start + ray * t - self.origin;
        let r = v.length() / (self.screen.pixel * RADIUS);
        (r.is_finite() && r > 0.06).then(|| (v.dot(self.v).atan2(v.dot(self.u)).to_degrees(), r))
    }
}
struct Drag {
    snap: Snapping,
    targets: Vec<f64>,
    aligned: bool,
    grip: Grip,
    screen: Screen,
    from: f64,
    angle: f64,
    ring: Option<Ring>,
    moving: bool,
    scale: bool,
}
impl Drag {
    fn update(&mut self, pos: Pos2, fine: bool) -> Option<Vec<(String, f64)>> {
        let g = &self.grip;
        let (by, step) = if let Some(ring) = self.ring {
            let (angle, r) = ring.sample(pos)?;
            let delta = (angle - self.angle).to_radians();
            self.angle += delta.sin().atan2(delta.cos()).to_degrees();
            (
                self.angle - self.from,
                if fine {
                    0.1
                } else if r < 0.7 {
                    45.
                } else if r <= 1.15 {
                    5.
                } else {
                    1.
                },
            )
        } else {
            // Snap the dimension being written. A centered cube moves a face
            // by only half its width change, and corner grips span several axes.
            let mut step = self.snap.step(self.screen.pixel).unwrap_or(0.);
            if self.scale {
                step /= g.along.length();
                step = step.min(g.value.abs() / 2.);
            }
            (self.screen.slide(g, pos)? - self.from, if fine { step / 10. } else { step })
        };
        self.aligned = false;
        if by.abs() < 1e-8 {
            return Some(g.values(g.value));
        }
        let raw = g.value + by;
        let mut value = if by.abs() < step / 2. {
            g.value
        } else if step > 0. {
            (raw / step).round() * step
        } else {
            raw
        };
        if !fine && self.snap.shape && self.ring.is_none() && !self.scale {
            let target = self.targets.iter().copied().min_by(|a, b| (a - raw).abs().total_cmp(&(b - raw).abs()));
            if let Some(v) = target
                && self
                    .screen
                    .project(g.at + g.along * by)
                    .distance(self.screen.project(g.at + g.along * (v - g.value)))
                    <= 6.
                && (self.moving || v > 0.)
            {
                value = v;
                self.aligned = true;
            }
        }
        let step = if self.aligned || by.abs() < step / 2. { 1e-6 } else { step.max(1e-6) };
        if self.scale && g.value < 0. {
            value = value.min(-step)
        } else if !self.moving && self.ring.is_none() {
            value = value.max(step.min(g.value))
        }
        value.is_finite().then(|| g.values(value))
    }
}

// Project the selected box and separate solids along the active handle.
// Collect targets only on press, before the first draft replaces the displayed mesh.
fn targets(mesh: &Mesh, part: &Part, grip: &Grip, moving: bool) -> Vec<f64> {
    // A mirrored UI handle can change a dimension without moving the grabbed
    // face. Only promise alignment for a face the engine actually displaces.
    let direct = part.sizes.iter().any(|h| {
        h.name == grip.name && V::from(h.at).distance(grip.at) < 1e-6 && V::from(h.along).distance(grip.along) < 1e-6
    });
    if !grip.proportional.is_empty()
        || (!moving && !direct)
        || part.corners.len() != 8
        || mesh.triangles.len() > 200_000
    {
        return vec![];
    }
    let dir = grip.along.normalize();
    let interval = |points: &[[f64; 3]]| {
        let mut a = f64::INFINITY;
        let mut b = f64::NEG_INFINITY;
        for &p in points {
            let v = V::from(p).dot(dir);
            a = a.min(v);
            b = b.max(v);
        }
        [a, (a + b) * 0.5, b]
    };
    let selected = interval(&part.corners);
    let at = [grip.at.dot(dir)];
    let anchors = if moving { selected.as_slice() } else { at.as_slice() };
    let mut lo = V::splat(f64::INFINITY);
    let mut hi = V::splat(f64::NEG_INFINITY);
    for &pt in &part.corners {
        lo = lo.min(pt.into());
        hi = hi.max(pt.into());
    }
    let mut values = Vec::new();
    for solid in mesh.components() {
        let Some(b) = solid.bounds() else { continue };
        if V::from(b.min).cmple(hi + V::splat(1e-6)).all() && V::from(b.max).cmpge(lo - V::splat(1e-6)).all() {
            continue;
        }
        for target in interval(&solid.vertices) {
            for anchor in anchors {
                values.push(grip.value + (target - anchor) / grip.along.length());
            }
        }
    }
    values
}

#[derive(Default)]
pub struct PartGizmo {
    screen: Option<Screen>,
    pub part: Option<Part>,
    pub moving: bool,
    drag: Option<Drag>,
    preview: Option<Surface>,
    event: Option<PartEvent>,
}
pub enum PartEvent {
    Pick(SurfaceHit),
    Change(Vec<(String, f64)>, bool),
    Cancel,
}
impl PartGizmo {
    pub fn has_corner_grips(part: &Part) -> bool {
        grips(part, false).iter().any(|g| !g.proportional.is_empty() && g.along.length_squared() >= 1e-18)
    }
    /// Last painted viewport center, or the positive face grip of a literal dimension.
    pub fn target_position(&self, dimension: Option<&str>) -> Option<Pos2> {
        let screen = self.screen?;
        let Some(name) = dimension else { return Some(screen.rect.center()) };
        let part = self.part.as_ref()?;
        if self.moving || part.transform == Some("rotate") {
            return None;
        }
        let grip = grips(part, false).into_iter().find(|g| g.name == name && g.along.length_squared() >= 1e-18)?;
        let pos = screen.project(grip.at);
        screen.rect.contains(pos).then_some(pos)
    }
    pub fn clear_preview(&mut self) {
        self.preview = None;
    }
    pub fn clear(&mut self) {
        self.drag = None;
        self.preview = None;
    }
    pub fn preview(&mut self, gpu: &RenderState, geometry: Arc<Geometry>) -> Result<(), &'static str> {
        let mut draft = SolidView::default();
        draft.replace_model(gpu, geometry)?;
        self.preview = draft.surface;
        Ok(())
    }
}
fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    p.distance(a + d * ((p - a).dot(d) / d.length_sq().max(1e-8)).clamp(0., 1.))
}
const COLORS: [Color32; 4] = [
    Color32::from_rgb(235, 76, 86),
    Color32::from_rgb(63, 185, 107),
    Color32::from_rgb(67, 134, 251),
    Color32::from_rgb(20, 190, 175),
];
impl Overlay for PartGizmo {
    fn has_handles(&self) -> bool {
        self.part.is_some()
    }
    fn drawing(&self) -> bool {
        self.drag.is_some()
    }
    fn draft(&mut self) -> Option<&mut Surface> {
        self.preview.as_mut()
    }
    fn paint(&mut self, ui: &Ui, response: &egui::Response, surface: &Surface, camera: &mut Camera, size: [u32; 2]) {
        let rect = response.rect;
        let screen = Screen {
            rect,
            matrix: DMat4::from_cols_array_2d(&camera.matrix(size).unwrap()),
            pixel: camera.focus_and_span().1 / f64::from(rect.height()),
            eye: V::from(camera.view_axes().map(|v| v[2])),
        };
        self.screen = Some(screen);
        let Some(part) = &self.part else { return };
        let painter = ui.painter_at(rect);
        let pos = response.interact_pointer_pos().or_else(|| response.hover_pos());
        let moving = self.moving || part.sizes.is_empty();
        let rotating = !moving && part.transform == Some("rotate");
        if part.corners.len() == 8 {
            for i in 0..8 {
                for bit in [1, 2, 4] {
                    if i & bit == 0 {
                        let segment = [i, i | bit].map(|j| screen.project(part.corners[j].into()));
                        painter.line_segment(segment, (1., Color32::from_rgb(80, 155, 220)));
                    }
                }
            }
        }
        let mut hover = None;
        let mut best = 10.;
        for g in grips(part, moving) {
            if g.along.length_squared() < 1e-18 {
                continue;
            }
            let color = COLORS[g.axis.min(3)];
            let at = screen.project(g.at);
            let dist = if rotating {
                let ring = Ring::new(&g, screen);
                let mut d = f32::INFINITY;
                let mut prev = ring.point(0., 1.);
                for j in 1..=120 {
                    let angle = (j as f64 * 3.).to_radians();
                    let next = ring.point(angle, 1.);
                    painter.line_segment([prev, next], (2., color));
                    if j % 5 == 0 {
                        painter.line_segment([next, ring.point(angle, 1.06)], (1., color));
                    }
                    if let Some(p) = pos {
                        d = d.min(distance(p, prev, next));
                    }
                    prev = next;
                }
                d
            } else if moving {
                let end = screen.project(g.at + g.along.normalize() * screen.pixel * 75.);
                if at.distance(end) < 14. {
                    continue;
                }
                painter.arrow(at, end - at, (3., color));
                pos.map_or(f32::INFINITY, |p| distance(p, at, end))
            } else {
                painter.rect_filled(Rect::from_center_size(at, Vec2::splat(13.)), 2., Color32::WHITE);
                painter.rect_filled(Rect::from_center_size(at, Vec2::splat(10.)), 1., color);
                pos.map_or(f32::INFINITY, |p| p.distance(at))
            };
            if dist < best {
                best = dist;
                hover = Some(g);
            }
        }
        if let Some(g) = hover
            && let Some(p) = pos
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.button_pressed(PointerButton::Primary)) {
                let ring = rotating.then(|| Ring::new(&g, screen));
                let from = if let Some(r) = ring { r.sample(p).map(|v| v.0) } else { screen.slide(&g, p) };
                if let Some(from) = from {
                    let snap = Snapping::get(ui.ctx());
                    let targets = if snap.shape
                        && !rotating
                        && (moving || part.transform != Some("scale"))
                        && let Geometry::Solid(mesh) = surface.geometry.as_ref()
                    {
                        targets(mesh, part, &g, moving)
                    } else {
                        vec![]
                    };
                    self.drag = Some(Drag {
                        snap,
                        targets,
                        aligned: false,
                        grip: g,
                        screen,
                        from,
                        angle: from,
                        ring,
                        moving,
                        scale: !moving && part.transform == Some("scale"),
                    });
                }
            }
        }
        if let Some(drag) = &mut self.drag {
            let released = ui.input(|i| i.pointer.button_released(PointerButton::Primary));
            if ui.input(|i| i.key_pressed(egui::Key::Escape) || (!i.pointer.primary_down() && !released)) {
                self.event = Some(PartEvent::Cancel);
                self.drag = None;
                return;
            }
            if let Some(p) = ui.input(|i| i.pointer.latest_pos())
                && let Some(values) = drag.update(p, ui.input(|i| i.modifiers.shift))
            {
                let label = format!("{}  {}{}", values[0].0, values[0].1, if drag.aligned { " · Shape" } else { "" });
                let text = painter.layout_no_wrap(label, egui::FontId::monospace(14.), Color32::WHITE);
                let extent = text.size() + egui::vec2(12., 6.);
                let left = if p.x + extent.x + 12. <= rect.right() { p.x + 12. } else { p.x - extent.x - 12. };
                let top = if p.y - extent.y - 12. >= rect.top() { p.y - extent.y - 12. } else { p.y + 12. };
                let origin = egui::pos2(left, top).min(rect.max - extent).max(rect.min);
                let area = Rect::from_min_size(origin, extent);
                painter.rect_filled(area, 4., Color32::from_rgb(16, 20, 26));
                painter.galley(area.min + egui::vec2(6., 3.), text, Color32::WHITE);
                self.event = Some(PartEvent::Change(values, released));
            } else if released {
                self.event = Some(PartEvent::Cancel);
            }
            if released {
                self.drag = None;
            }
        }
    }
}
impl SolidView {
    pub fn edit_part(&mut self, ui: &mut Ui, tool: &mut PartGizmo) -> Option<PartEvent> {
        tool.screen = None;
        let hit = self.draw(ui, false, true, Some(tool));
        tool.event.take().or_else(|| hit.map(PartEvent::Pick))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cube(source: &str) -> Part {
        part_and_mesh(source).0
    }
    fn part_and_mesh(source: &str) -> (Part, Mesh) {
        let mut files = scad_engine::MemoryFiles::default();
        files.insert("a.scad", source.as_bytes());
        let mut engine = scad_engine::Engine::default();
        let out = engine.render(&scad_engine::Job {
            path: "a.scad",
            files: &files,
            overrides: &[],
            options: Default::default(),
            cancelled: &|| false,
        });
        let part = engine.select(&out, [1., 1., 10.], [0., 0., 1.], &|| false).parts.pop().unwrap();
        let geo = out.rendered.geometry.unwrap();
        let Geometry::Solid(mesh) = geo.as_ref() else { panic!() };
        (part, mesh.clone())
    }
    #[test]
    fn only_the_moving_face_of_an_uncentered_cube_aligns_to_another_solid() {
        let (part, mesh) = part_and_mesh("cube([20,15,10]); translate([24,0,0]) cube([5,5,5]);");
        let handles = grips(&part, false);
        assert!(targets(&mesh, &part, &handles[0], false).contains(&24.));
        assert!(targets(&mesh, &part, &handles[1], false).is_empty());
        assert!(targets(&mesh, &part, &handles[6], false).is_empty());
        assert!(targets(&mesh, &part, &grips(&part, true)[0], true).contains(&4.));
    }
    #[test]
    fn box_handles_resize_proportionally_only_for_literal_dimensions() {
        assert!(PartGizmo::has_corner_grips(&cube("cube([20,15,10]);")));
        assert!(!PartGizmo::has_corner_grips(&cube("cylinder(h=10,r=15);")));
        let full = grips(&cube("cube([20,15,10]);"), false);
        assert_eq!(full.len(), 14);
        assert_eq!(full[0].along, -full[1].along);
        let values = full[6].values(40.);
        assert_eq!(values, vec![("Width".into(), 40.), ("Depth".into(), 30.), ("Height".into(), 20.)]);
        let partial = grips(&cube("w=20;cube([w,15,10]);"), false);
        assert_eq!(partial.len(), 4);
        assert!(partial.iter().all(|g| g.proportional.is_empty()));
    }
    #[test]
    fn ring_wrap_and_snap_depend_on_radius_and_shift() {
        let size = [800, 600];
        let mut c = Camera::fit([-10.; 3], [10.; 3], size).unwrap();
        c.look(0., 0.);
        c.set_orthographic(true);
        let screen = Screen {
            rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.)),
            matrix: DMat4::from_cols_array_2d(&c.matrix(size).unwrap()),
            pixel: c.focus_and_span().1 / 600.,
            eye: V::Z,
        };
        let grip = Grip { name: "Z", value: 0., at: V::ZERO, along: V::Z, axis: 2, proportional: vec![] };
        let ring = Ring::new(&grip, screen);
        let mut drag = Drag {
            snap: Default::default(),
            targets: vec![],
            aligned: false,
            grip,
            screen,
            from: 175.,
            angle: 175.,
            ring: Some(ring),
            moving: false,
            scale: false,
        };
        for (r, fine, expected) in [(0.5, false, 45.), (1., false, 30.), (1.3, false, 28.), (1., true, 28.2)] {
            let pos = ring.point(203.2f64.to_radians(), r);
            assert_eq!(drag.update(pos, fine).unwrap()[0].1, expected);
        }
    }
    #[test]
    fn slide_in_world_units_and_shift_precision() {
        let size = [800, 600];
        let mut camera = Camera::fit([0.; 3], [20., 15., 10.], size).unwrap();
        camera.look(0., 0.);
        camera.set_orthographic(true);
        let screen = Screen {
            rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.)),
            matrix: DMat4::from_cols_array_2d(&camera.matrix(size).unwrap()),
            pixel: camera.focus_and_span().1 / 600.,
            eye: V::Z,
        };
        let grip = grips(&cube("cube([20,15,10]);"), true).remove(0);
        let origin = grip.at;
        let mut drag = Drag {
            snap: Snapping { mm: 0.5, ..Default::default() },
            targets: vec![],
            aligned: false,
            grip,
            screen,
            from: 0.,
            angle: 0.,
            ring: None,
            moving: true,
            scale: false,
        };
        let pos = screen.project(origin + V::X * 1.24);
        assert_eq!(drag.update(pos, false).unwrap()[0].1, 1.);
        assert_eq!(drag.update(pos, true).unwrap()[0].1, 1.25);
        drag.snap.grid = false;
        assert!((drag.update(pos, false).unwrap()[0].1 - 1.24).abs() < 0.001);
        drag.targets = vec![1.3];
        assert_eq!(drag.update(pos, false).unwrap()[0].1, 1.3);
        assert!(drag.aligned);
        drag.snap.shape = false;
        assert!((drag.update(pos, false).unwrap()[0].1 - 1.24).abs() < 0.001);
        drag.moving = false;
        drag.snap.grid = true;
        for (start, step, shrink) in [(0.8, 1., 0.6), (6., 10., 5.1)] {
            drag.grip.value = start;
            drag.snap.mm = step;
            let point = screen.project(origin - V::X * shrink);
            assert_eq!(drag.update(point, false).unwrap()[0].1, start);
            assert!(drag.update(point, true).unwrap()[0].1 < start);
        }
    }
}
