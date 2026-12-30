//! Face-local drawing and snapping. Keep unfinished strokes out of the SCAD document.
use super::*;
use egui::{Color32, Pos2, Rect};
use glam::{DMat4, DQuat, DVec2, DVec3 as V, EulerRot};
use scad_engine::{Drawing, Plane, Shape2d};
type Point = [f64; 2];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pen {
    Rectangle,
    Circle,
    Outline,
}
fn tidy(n: f64) -> f64 {
    (n * 1e6).round() / 1e6
}
struct Face {
    hit: SurfaceHit,
    origin: V,
    rotation: DQuat,
    snaps: Vec<Point>,
}
impl Face {
    fn new(mesh: &Mesh, hit: SurfaceHit, plane: Plane) -> Self {
        let [x, y, z] = plane.rotation.map(f64::to_radians);
        let rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x);
        let origin = V::from(plane.origin);
        let mut snaps = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut add = |p: V| {
            let local = rotation.inverse() * (p - origin);
            let point = [tidy(local.x), tidy(local.y)];
            if local.z.abs() < 1e-5 && seen.insert(point.map(|x| (x * 1e6) as i64)) {
                snaps.push(point);
            }
        };
        for edge in curve::curves(mesh) {
            let points: Vec<_> = edge.points.into_iter().map(V::from).collect();
            if points.first() != points.last() {
                add(points[0]);
                add(*points.last().unwrap());
            }
            if let Some((c, r, _)) = measure::circle(&points)
                && points
                    .iter()
                    .all(|p| (p.distance(c) - r).abs() < 1e-5 && (rotation.inverse() * (*p - origin)).z.abs() < 1e-5)
            {
                add(c);
            }
        }
        Self { hit, origin, rotation, snaps }
    }
    fn world(&self, [x, y]: Point) -> V {
        self.origin + self.rotation * V::new(x, y, 0.)
    }
}
struct Canvas<'a> {
    face: &'a Face,
    matrix: DMat4,
    rect: Rect,
}
impl Canvas<'_> {
    fn project(&self, p: Point) -> Pos2 {
        let ndc = self.matrix.project_point3(self.face.world(p));
        self.rect.center() + egui::vec2(ndc.x as f32 * self.rect.width(), -ndc.y as f32 * self.rect.height()) * 0.5
    }
    fn local(&self, pos: Pos2) -> Option<DVec2> {
        let v = (pos - self.rect.center()) * 2. / self.rect.size();
        let inverse = self.matrix.inverse();
        let point = |z| {
            self.face.rotation.inverse()
                * (inverse.project_point3(V::new(v.x.into(), -f64::from(v.y), z)) - self.face.origin)
        };
        let a = point(0.);
        let d = point(1.) - a;
        let t = -a.z / d.z;
        (t.is_finite() && t >= 0.).then(|| (a + d * t).truncate())
    }
    fn at(&self, pos: Pos2, first: Option<Point>, snapping: Snapping, pixel: f64) -> Option<Point> {
        let here = self.local(pos)?;
        if let Some((_, p)) = first
            .into_iter()
            .chain(self.face.snaps.iter().copied().filter(|_| snapping.shape))
            .map(|p| (self.project(p).distance(pos), p))
            .filter(|(d, _)| *d < 10.)
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            return Some(p);
        }
        let Some(spacing) = snapping.step(pixel) else { return Some(here.to_array().map(tidy)) };
        Some(here.to_array().map(|v| tidy((v / spacing).round() * spacing)))
    }
}
fn shape(pen: Pen, points: &[Point]) -> Option<Shape2d> {
    let a = *points.first()?;
    let b = *points.last()?;
    match pen {
        Pen::Rectangle if a[0] != b[0] && a[1] != b[1] => {
            Some(Shape2d::Rectangle([0, 1].map(|i| a[i].min(b[i])), [0, 1].map(|i| a[i].max(b[i]))))
        }
        Pen::Circle if a != b => Some(Shape2d::Circle { center: a, radius: tidy(DVec2::from(a).distance(b.into())) }),
        Pen::Outline if points.len() > 2 => Some(Shape2d::Polygon(points.to_vec())),
        _ => None,
    }
}
fn outline(shape: &Shape2d) -> Vec<Point> {
    match shape {
        Shape2d::Rectangle(a, b) => vec![*a, [a[0], b[1]], *b, [b[0], a[1]], *a],
        Shape2d::Circle { center, radius } => (0..=72)
            .map(|i| {
                let (s, c) = (i as f64 * std::f64::consts::TAU / 72.).sin_cos();
                [center[0] + radius * c, center[1] + radius * s]
            })
            .collect(),
        Shape2d::Polygon(p) => p.iter().chain(p.first()).copied().collect(),
    }
}
#[derive(Default)]
pub struct Sketch {
    face: Option<Face>,
    pub shapes: Vec<Shape2d>,
    pen: Option<Pen>,
    points: Vec<Point>,
    press: Option<Point>,
    source: std::sync::Weak<Geometry>,
    changed: bool,
    preview: Option<Surface>,
    pub problem: Option<&'static str>,
}
impl Sketch {
    pub fn face(&self) -> Option<SurfaceHit> {
        self.face.as_ref().map(|f| f.hit)
    }
    pub fn pen(&self) -> Option<Pen> {
        self.pen
    }
    pub fn start(&mut self, pen: Option<Pen>) {
        self.press = None;
        self.pen = pen;
        self.points.clear();
    }
    pub fn drawing_request(&self, height: f64, is_cut: bool) -> Option<(SurfaceHit, Drawing)> {
        Some((self.face()?, Drawing { shapes: self.shapes.clone(), height, is_cut }))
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
    fn finish(&mut self) {
        if let Some(pen) = self.pen
            && let Some(s) = shape(pen, &self.points)
        {
            self.shapes.push(s);
            self.start(None);
            self.changed = true;
        }
    }
    fn add(&mut self, p: Point) {
        if self.pen == Some(Pen::Outline) && self.points.len() > 2 && self.points[0] == p {
            self.finish();
            return;
        }
        if self.points.contains(&p) {
            return;
        }
        self.points.push(p);
        if self.pen != Some(Pen::Outline) && self.points.len() == 2 {
            self.finish();
            self.points.truncate(1);
        }
    }
    fn pick(&mut self, mesh: &Mesh, hit: Hit, camera: &mut Camera, size: [u32; 2]) -> Option<()> {
        let surface = SurfaceHit::from_hit(mesh, hit)?;
        let (min, max) = measure::Topology::new(mesh).flat_bounds(mesh, hit)?;
        let plane = Plane::on_mesh(mesh, surface.point, surface.normal)?;
        camera.straight(min, max, plane.rotation, size);
        self.face = Some(Face::new(mesh, surface, plane));
        self.start(Some(Pen::Rectangle));
        Some(())
    }
}
impl Overlay for Sketch {
    fn draft(&mut self) -> Option<&mut Surface> {
        self.preview.as_mut()
    }
    fn drawing(&self) -> bool {
        self.pen.is_some()
    }
    fn paint(&mut self, ui: &Ui, response: &egui::Response, surface: &Surface, camera: &mut Camera, size: [u32; 2]) {
        if !self.source.ptr_eq(&Arc::downgrade(&surface.geometry)) {
            *self =
                Self { source: Arc::downgrade(&surface.geometry), changed: self.face.is_some(), ..Default::default() };
        }
        let rect = response.rect;
        let click = response.clicked_by(PointerButton::Primary);
        if !self.drawing()
            && self.shapes.is_empty()
            && click
            && let Some(pos) = response.interact_pointer_pos()
        {
            let at = (pos - rect.min) * ui.ctx().pixels_per_point();
            if let Some(hit) = surface.pick(*camera, [at.x.into(), at.y.into()], size)
                && let Geometry::Solid(mesh) = surface.geometry.as_ref()
            {
                self.face = None;
                self.problem = self
                    .pick(mesh, hit, camera, size)
                    .is_none()
                    .then_some("This surface is not flat. Click a flat face.");
                ui.ctx().request_repaint();
            }
            return;
        }
        if self.drawing() && !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.press.take().is_none() && self.points.pop().is_none() {
                    self.start(None);
                }
                ui.ctx().request_repaint();
                return;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.finish();
            }
        }
        let Some(face) = &self.face else { return };
        let matrix = DMat4::from_cols_array_2d(&camera.matrix(size).unwrap());
        let canvas = Canvas { face, matrix, rect };
        let painter = ui.painter_at(rect);
        let color = Color32::from_rgb(255, 178, 40);
        let line = |points: Vec<Point>| {
            painter.add(egui::Shape::line(points.into_iter().map(|p| canvas.project(p)).collect(), (2., color)));
        };
        for s in &self.shapes {
            line(outline(s));
        }
        let Some(pen) = self.pen else { return };
        let mut snapping = Snapping::get(ui.ctx());
        let pixel = camera.focus_and_span().1 / f64::from(rect.height());
        if ui.input(|i| i.modifiers.shift) {
            snapping.shape = false;
            snapping.mm = snapping.step(pixel).unwrap_or_default() / 10.;
        }
        for &p in face.snaps.iter().filter(|_| snapping.shape) {
            painter.circle_filled(canvas.project(p), 3., Color32::from_rgb(67, 162, 255));
        }
        let pos = response.interact_pointer_pos().or_else(|| response.hover_pos());
        let Some(pos) = pos.filter(|p| rect.contains(*p)) else { return };
        let Some(at) = canvas.at(pos, self.points.first().copied().filter(|_| pen == Pen::Outline), snapping, pixel)
        else {
            return;
        };
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.button_pressed(PointerButton::Primary)) {
            self.press = Some(at);
        }
        let mut path = self.points.clone();
        let drag = response.dragged_by(PointerButton::Primary) || response.drag_stopped_by(PointerButton::Primary);
        if drag
            && pen != Pen::Outline
            && path.is_empty()
            && let Some(p) = self.press
        {
            path.push(p);
        }
        path.push(at);
        let mut label = format!("{}, {}", at[0], at[1]);
        if pen == Pen::Outline {
            if path.len() > 1 {
                label = format!("{:.2}", DVec2::from(path[path.len() - 2]).distance(at.into()));
                line(path);
            }
        } else if let Some(s) = shape(pen, &path) {
            label = match &s {
                Shape2d::Circle { radius, .. } => format!("r {radius}"),
                Shape2d::Rectangle(a, b) => format!("{} × {}", tidy(b[0] - a[0]), tidy(b[1] - a[1])),
                _ => label,
            };
            line(outline(&s));
        }
        let dot = canvas.project(at);
        painter.circle_filled(dot, 4., color);
        painter.text(
            dot + egui::vec2(12., -12.),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::monospace(14.),
            ui.visuals().text_color(),
        );
        if click || response.drag_stopped_by(PointerButton::Primary) {
            let start = self.press.take();
            if start.is_none() && !click {
                return;
            }
            if !click
                && pen != Pen::Outline
                && self.points.is_empty()
                && let Some(p) = start
            {
                self.add(p);
            }
            self.add(at);
            ui.ctx().request_repaint();
        }
    }
}
impl SolidView {
    pub fn sketch(&mut self, ui: &mut Ui, tool: &mut Sketch) -> bool {
        self.draw(ui, false, false, Some(tool));
        std::mem::take(&mut tool.changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draw_shapes_in_both_directions_and_close_polygon() {
        let mut s = Sketch::default();
        s.start(Some(Pen::Rectangle));
        s.add([6., 7.]);
        s.add([-2., 4.]);
        assert!(matches!(s.shapes[0], Shape2d::Rectangle([-2., 4.], [6., 7.])));
        s.start(Some(Pen::Circle));
        s.add([0., 0.]);
        s.add([3., 4.]);
        assert!(matches!(s.shapes[1], Shape2d::Circle { radius: 5., .. }));
        s.start(Some(Pen::Outline));
        s.add([0., 0.]);
        s.add([4., 0.]);
        s.add([0., 0.]);
        s.finish();
        assert_eq!(s.shapes.len(), 2);
        s.start(Some(Pen::Outline));
        for p in [[0., 0.], [4., 0.], [0., 5.], [0., 0.]] {
            s.add(p);
        }
        assert!(matches!(&s.shapes[2],Shape2d::Polygon(p) if p.len()==3));
        assert!(s.pen.is_none());
    }
    #[test]
    fn angled_plane_round_trips_and_snaps_in_both_projections() {
        let rotation = DQuat::from_rotation_x(0.8);
        let face = Face {
            origin: V::Z,
            rotation,
            hit: SurfaceHit { point: [0.; 3], normal: [0., 0., 1.] },
            snaps: vec![[1., 2.]],
        };
        let size = [640, 480];
        let rect = Rect::from_min_size(egui::pos2(124., 51.), egui::vec2(640., 480.));
        let mut camera = Camera::fit([-6.; 3], [6.; 3], size).unwrap();
        for ortho in [false, true] {
            camera.set_orthographic(ortho);
            let screen = Canvas { face: &face, rect, matrix: DMat4::from_cols_array_2d(&camera.matrix(size).unwrap()) };
            let pos = screen.project([1., 2.]);
            assert!((screen.local(pos).unwrap() - DVec2::new(1., 2.)).length() < 1e-5);
            let near = pos + egui::vec2(2., 1.);
            assert_eq!(screen.at(near, None, Snapping::default(), 0.1), Some([1., 2.]));
            let free = Snapping { grid: false, shape: false, mm: 5. };
            assert_ne!(screen.at(near, None, free, 0.1), Some([1., 2.]));
            assert_eq!(screen.at(near, None, Snapping { grid: true, ..free }, 0.1), Some([0., 0.]));
        }
    }
}
