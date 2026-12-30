//! Shared interactive solid preview for SCAD and Maker Workbox.
use egui::{PointerButton, Sense, Ui};
use egui_wgpu::RenderState;
use scad_engine::{Bounds, Geometry, Mesh};
use std::sync::Arc;
use workbox_viewport::{Camera, Hit, Triangle};
use workbox_viewport_gpu::MeshPass;

pub use workbox_ui::{DimensionField, theme};
mod compass;
mod curve;
pub use curve::EdgeSelection;
mod guides;
#[cfg(not(target_arch = "wasm32"))]
mod picture;
#[cfg(not(target_arch = "wasm32"))]
pub use picture::Readback;
/// Register once when the host creates a four-sample egui render target.
/// Single-sample hosts require no setup.
pub fn register_msaa4(gpu: &RenderState) {
    gpu.renderer.write().callback_resources.insert(Msaa4);
}
struct Msaa4;
struct Scene {
    camera: Camera,
    size: [u32; 2],
    options: ViewOptions,
    floor: f64,
    bed: Option<[f64; 2]>,
    dark: bool,
}
impl Scene {
    fn paint(&self, ui: &Ui, rect: egui::Rect, pass: &MeshPass) {
        if !self.options.hide_grid {
            guides::grid(ui.painter(), rect, self.camera, self.size, self.floor, self.dark);
        }
        if let Some(bed) = self.bed {
            guides::bed(ui.painter(), rect, self.camera, self.size, bed, self.dark);
        }
        if self.options.axes {
            guides::axes(ui.painter(), rect, self.camera, self.size);
        }
        pass.paint(ui, rect, self.camera);
    }
}
mod measure;
mod parts;
mod readout;
mod section;
mod sketch;
mod snapping;
pub use parts::{PartEvent, PartGizmo};
pub use sketch::{Pen, Sketch};
pub use snapping::Snapping;
fn model_rect(frame: egui::Rect, handles: bool) -> egui::Rect {
    // Keep controls clear of the grips when the model fills a small pane.
    if !handles || frame.width() < 350. || frame.height() < 240. || frame.width() >= 520. {
        return frame;
    }
    let width = frame.width() - 150.;
    egui::Rect::from_center_size(frame.center() - egui::vec2(75., 0.), egui::vec2(width, frame.height().min(width)))
}
// Reserve vertical room for the compass and the dimension card in short panes.
// Scale the projection so that a resize never overwrites a user's camera distance.
fn overlay_scale(size: egui::Vec2) -> f64 {
    ((size.y - 158.) / size.x.min(size.y).max(1.)).clamp(0.58, 1.) as f64
}
trait Overlay {
    fn has_handles(&self) -> bool {
        false
    }
    fn draft(&mut self) -> Option<&mut Surface>;
    fn drawing(&self) -> bool {
        false
    }
    fn paint(&mut self, ui: &Ui, response: &egui::Response, surface: &Surface, camera: &mut Camera, size: [u32; 2]);
}
pub use compass::Compass as ViewOptions;
pub use section::{Axis, Section};
pub use workbox_viewport_gpu::Style;

fn visible(mesh: &Mesh, i: usize) -> bool {
    mesh.colors.get(i).is_none_or(|c| *c == scad_engine::Color::NONE || c.components()[3] > 0)
}

/// A point in model space and the outward unit normal of its triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

fn face_normal(mesh: &Mesh, i: usize) -> [f64; 3] {
    let [a, b, c] = mesh.triangles[i].map(|j| mesh.vertices[j as usize]);
    let n = [0, 1, 2].map(|j| {
        let l = (j + 1) % 3;
        let r = (j + 2) % 3;
        (b[l] - a[l]) * (c[r] - a[r]) - (b[r] - a[r]) * (c[l] - a[l])
    });
    let len = n.iter().map(|v| v * v).sum::<f64>().sqrt();
    n.map(|v| v / len)
}

impl SurfaceHit {
    fn from_hit(mesh: &Mesh, hit: Hit) -> Option<Self> {
        if hit.part == u64::MAX {
            return None;
        }
        let normal = face_normal(mesh, hit.part as usize);
        normal.iter().all(|x| x.is_finite()).then_some(Self { point: hit.point, normal })
    }
}

fn edges(mesh: &Mesh, style: Style) -> Vec<[u32; 2]> {
    if style == Style::Shaded {
        return Vec::new();
    }
    let mut pairs = Vec::with_capacity(mesh.triangles.len() * 3);
    for (i, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        if !visible(mesh, i) {
            continue;
        }
        for [x, y] in [[a, b], [b, c], [c, a]] {
            pairs.push(([x.min(y), x.max(y)], i as u32));
        }
    }
    pairs.sort_unstable_by_key(|p| p.0);
    let normal = |i: u32| face_normal(mesh, i as usize);
    pairs
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|group| {
            if style == Style::Wireframe || group.len() != 2 {
                return true;
            }
            let a = normal(group[0].1);
            let b = normal(group[1].1);
            a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>().abs() < 20_f64.to_radians().cos()
        })
        .map(|group| group[0].0)
        .collect()
}

/// One solid per preview. Camera navigation never regenerates the mesh.
#[derive(Default)]
pub struct SolidView {
    reserve_primary: bool,
    primary_pressed: bool,
    bed: Option<[f64; 2]>,
    projection: Option<(glam::DMat4, egui::Rect)>,
    hover_pick: Option<(egui::Pos2, Option<SurfaceHit>)>,
    #[cfg(not(target_arch = "wasm32"))]
    picture: Option<picture::Picture>,
    surface: Option<Surface>,
    camera: Option<Camera>,
    pending_log_zoom: f64,
    pending_fit: bool,
    fixed_frame: bool,
    pending_face: Option<Region>,
    zoom_anchor: [f64; 2],
    options: compass::Compass,
    start: Option<measure::Pick>,
    end: Option<measure::Pick>,
}

pub struct Region {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub facing: [f64; 3],
}
pub struct FaceMark<'a> {
    pub faces: &'a [u32],
    pub color: [u8; 3],
    pub selected: bool,
}

struct Surface {
    geometry: Arc<Geometry>,
    bounds: Bounds,
    pass: MeshPass,
    cut: Option<section::Cut>,
    summary: Option<(String, bool)>,
    topology: Option<measure::Topology>,
}

impl Surface {
    fn pick(&self, camera: Camera, pixel: [f64; 2], size: [u32; 2]) -> Option<Hit> {
        let Geometry::Solid(mesh) = &*self.geometry else { return None };
        if let Some(cut) = &self.cut {
            return cut.pick(camera, pixel, size, mesh, !self.pass.shows_cut_face());
        }
        camera.pick(pixel, size, triangles(mesh))
    }
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = Triangle> + '_ {
    mesh.triangles
        .iter()
        .enumerate()
        .filter(|(i, _)| visible(mesh, *i))
        .map(|(i, indices)| Triangle { part: i as u64, vertices: indices.map(|index| mesh.vertices[index as usize]) })
}

impl SolidView {
    /// Keep animated translations visible relative to the original camera.
    pub fn set_fixed_frame(&mut self, fixed: bool) {
        self.fixed_frame = fixed;
    }
    /// Center the model at the current orientation using the next frame's viewport.
    pub fn fit(&mut self) {
        self.pending_fit = true;
        self.pending_face = None;
        self.pending_log_zoom = 0.;
    }
    pub fn options(&mut self) -> &mut ViewOptions {
        &mut self.options
    }
    fn advance_zoom(&mut self, scroll: f64, dt: f64) -> bool {
        let Some(camera) = self.camera.as_mut() else { return false };
        // Accumulate in log space so wheel steps multiply and opposite inputs cancel.
        let speed = self.options.zoom_speed;
        let pending =
            self.pending_log_zoom + scroll * 0.003 * if speed.is_finite() { speed.clamp(0.25, 3.) } else { 1. };
        if pending == 0.0 {
            self.pending_log_zoom = 0.0;
            return false;
        }
        let remaining = pending * (-dt.clamp(0.001, 0.05) / 0.05).exp();
        self.pending_log_zoom = if remaining.abs() < 1e-5 { 0.0 } else { remaining };
        camera.zoom_at((pending - self.pending_log_zoom).exp(), self.zoom_anchor);
        self.pending_log_zoom != 0.0
    }
    /// The last successful upload can still be displayed while its replacement renders.
    pub fn has_model(&self) -> bool {
        self.surface.is_some()
    }
    /// Millimetres per logical screen point at the current camera target.
    pub fn pixel_size(&self) -> Option<f64> {
        Some(self.camera?.focus_and_span().1 / f64::from(self.projection?.1.height()))
    }

    /// Keep SCAD's original solid or planar dimensions when uploading the display mesh.
    pub fn replace_model(&mut self, gpu: &RenderState, geometry: Arc<Geometry>) -> Result<(), &'static str> {
        let summary = readout::summary(&geometry);
        let flat = matches!(&*geometry, Geometry::Flat(_));
        let display = match &*geometry {
            Geometry::Solid(_) => geometry,
            Geometry::Flat(shape) => Arc::new(Geometry::Solid(shape.to_mesh())),
        };
        self.replace(gpu, display)?;
        if let Some(s) = self.surface.as_mut() {
            s.summary = Some((summary, flat));
        }
        Ok(())
    }
    /// Show the physical plate behind the packed parts. Only the camera and guides use these bounds.
    pub fn set_build_plate(&mut self, bed: Option<[f64; 2]>) {
        let bed = bed.filter(|dims| dims.iter().all(|v| v.is_finite() && *v > 0.));
        if self.bed != bed {
            self.camera = None;
            self.bed = bed;
        }
    }
    fn framing(&self, mut bounds: Bounds) -> Bounds {
        if let Some([width, depth]) = self.bed {
            bounds.min = bounds.min.map(|v| v.min(0.));
            bounds.max[0] = bounds.max[0].max(width);
            bounds.max[1] = bounds.max[1].max(depth);
        }
        bounds
    }

    /// Replace geometry after a successful render. Keep the current camera and clear picks.
    pub fn replace(&mut self, gpu: &RenderState, geometry: Arc<Geometry>) -> Result<(), &'static str> {
        self.hover_pick = None;
        let Geometry::Solid(mesh) = &*geometry else {
            return Err("Select a solid model for this view.");
        };
        let bounds = mesh.bounds().ok_or("The solid is empty.")?;
        let vertices: Vec<_> = mesh.vertices.iter().map(|v| v.map(|n| n as f32)).collect();
        let colors: Vec<_> =
            mesh.colors.iter().map(|c| (*c != scad_engine::Color::NONE).then(|| c.components())).collect();
        let samples = if gpu.renderer.read().callback_resources.get::<Msaa4>().is_some() { 4 } else { 1 };
        let pass = MeshPass::sampled(
            &gpu.device,
            gpu.target_format,
            &vertices,
            mesh.triangles.as_flattened(),
            &colors,
            samples,
        )?;
        let frame = self.framing(bounds);
        self.camera = self.camera.and_then(|camera| camera.with_bounds(frame.min, frame.max));
        self.pending_face = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.picture = None;
        }
        self.surface = Some(Surface { geometry, bounds, pass, cut: None, topology: None, summary: None });
        self.start = None;
        self.end = None;
        Ok(())
    }

    /// Apply the framing request once the current panel layout gives us the viewport size.
    pub fn focus_region(&mut self, region: Region) {
        self.pending_log_zoom = 0.;
        self.pending_face = Some(region);
    }
    pub fn mark_faces<'a>(&mut self, marks: impl IntoIterator<Item = FaceMark<'a>>) -> Result<(), &'static str> {
        let Some(surface) = &mut self.surface else { return Ok(()) };
        let Geometry::Solid(mesh) = surface.geometry.as_ref() else { return Ok(()) };
        surface.pass.set_marks(marks.into_iter().map(|m| workbox_viewport_gpu::Mark {
            triangles: m.faces.iter().filter_map(|&i| mesh.triangles.get(i as usize).copied()).collect(),
            color: m.color,
            selected: m.selected,
        }))
    }
    /// Project an overlay using the exact matrix and viewport from the last frame.
    pub fn project_point(&self, point: [f64; 3]) -> Option<egui::Pos2> {
        let (matrix, rect) = self.projection?;
        let p = matrix.project_point3(point.into());
        (0.0..=1.0)
            .contains(&p.z)
            .then(|| rect.center() + egui::vec2(p.x as f32 * rect.width(), -p.y as f32 * rect.height()) * 0.5)
    }
    /// Intersect a pointer ray with a horizontal work plane using the rendered camera.
    pub fn point_on_plane(&self, pointer: egui::Pos2, z: f64) -> Option<[f64; 2]> {
        let (matrix, rect) = self.projection?;
        let uv = (pointer - rect.center()) * 2. / rect.size();
        let inv = matrix.inverse();
        let at = |depth| inv.project_point3(glam::dvec3(f64::from(uv.x), -f64::from(uv.y), depth));
        let a = at(0.);
        let dir = at(0.5) - a;
        if dir.z.abs() < 1e-5 * dir.length() {
            return None;
        }
        let t = (z - a.z) / dir.z;
        let p = a + t * dir;
        (t >= 0. && p.is_finite()).then_some([p.x, p.y])
    }
    /// A host overlay owns the primary gesture this frame. Pan and zoom stay available.
    pub fn reserve_primary(&mut self) {
        self.reserve_primary = true;
    }
    /// True only when the canvas itself received the press, excluding overlaid controls.
    pub fn primary_pressed(&self) -> bool {
        self.primary_pressed
    }
    pub fn hovered_surface(&self) -> Option<SurfaceHit> {
        self.hover_pick.and_then(|(_, hit)| hit)
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.interact(ui, true);
    }
    pub fn interact(&mut self, ui: &mut Ui, measure: bool) {
        self.draw(ui, measure, false, None);
    }

    /// Return a face for the active surface tool or a modifier click. Ordinary
    /// measurements and camera navigation are unchanged for other callers.
    pub fn inspect(&mut self, ui: &mut Ui, measure: bool, tool: bool) -> Option<SurfaceHit> {
        let pick = tool || ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        self.draw(ui, measure, pick, None)
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        measure: bool,
        pick: bool,
        mut tool: Option<&mut dyn Overlay>,
    ) -> Option<SurfaceHit> {
        let reserved = std::mem::take(&mut self.reserve_primary);
        self.primary_pressed = false;
        let mut clicked = None;
        let Some(bounds) = self.surface.as_ref().map(|surface| surface.bounds) else {
            self.hover_pick = None;
            self.projection = None;
            ui.centered_and_justified(|ui| ui.label("No solid to display"));
            return None;
        };
        if !measure || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.start = None;
            self.end = None;
        }
        let (id, frame) = ui.allocate_space(ui.available_size());
        let rect = model_rect(frame, tool.as_ref().is_some_and(|t| t.has_handles()));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        self.primary_pressed = ui.input(|i| i.pointer.primary_pressed())
            && (response.is_pointer_button_down_on() || response.clicked_by(PointerButton::Primary));
        let scale = ui.ctx().pixels_per_point();
        let screen = ui.input(|i| i.viewport_rect().size()) * scale;
        let viewport = egui::epaint::ViewportInPixels::from_points(
            &rect,
            scale,
            [screen.x.round() as u32, screen.y.round() as u32],
        );
        let size = [viewport.width_px as u32, viewport.height_px as u32];
        if size.contains(&0) {
            self.projection = None;
            self.hover_pick = None;
            return None;
        }
        if self.camera.is_none() {
            self.pending_log_zoom = 0.0;
            let frame = self.framing(bounds);
            self.camera = Camera::fit(frame.min, frame.max, size);
        }
        if let Some(camera) = &mut self.camera {
            let scad = self.surface.as_ref().is_some_and(|s| s.summary.is_some());
            if scad && !self.fixed_frame {
                camera.follow_model(size);
            }
            let scale = if rect != frame {
                0.8
            } else if scad {
                overlay_scale(rect.size())
            } else {
                1.
            };
            camera.set_projection_scale(scale);
        }
        if let (Some(camera), Some(region)) = (&mut self.camera, self.pending_face.take()) {
            camera.face(region.min, region.max, region.facing, size);
        }
        let scroll =
            if response.hovered() { ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y)) } else { 0.0 };
        if scroll != 0.0
            && let Some(pos) = response.hover_pos()
        {
            let offset = (pos - rect.center()) / rect.height();
            self.zoom_anchor = [offset.x.into(), offset.y.into()];
        }
        if self.advance_zoom(scroll.into(), ui.input(|i| i.stable_dt.into())) {
            ui.ctx().request_repaint();
        }
        let (Some(surface), Some(camera)) = (&mut self.surface, self.camera.as_mut()) else {
            return None;
        };
        camera.set_orthographic(self.options.orthographic);
        if self.pending_fit || (!reserved && response.double_clicked() && tool.is_none() && !measure && !pick) {
            camera.refit(size);
            self.pending_log_zoom = 0.;
            self.pending_fit = false;
        }
        let delta = response.drag_delta();
        if response.dragged_by(PointerButton::Primary) && (reserved || tool.as_ref().is_some_and(|t| t.drawing())) {
            // The host or pen consumes this drag.
        } else if response.dragged_by(PointerButton::Primary) {
            camera.orbit([f64::from(-delta.x) * 0.01, f64::from(-delta.y) * 0.01]);
        } else if response.dragged() {
            camera.pan([(delta.x * scale).into(), (delta.y * scale).into()], size[1]);
        }
        if pick
            && surface.pass.style() != self.options.style
            && let Geometry::Solid(mesh) = surface.geometry.as_ref()
        {
            surface.pass.set_style(self.options.style, &edges(mesh, self.options.style));
        }
        if !reserved
            && (measure || pick)
            && response.clicked_by(PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let p = (pos - rect.min) * scale;
            let hit = surface.pick(*camera, [p.x.into(), p.y.into()], size);
            if pick && let Geometry::Solid(mesh) = surface.geometry.as_ref() {
                clicked = hit.and_then(|hit| SurfaceHit::from_hit(mesh, hit));
            } else {
                let selection = hit.map(|h| {
                    let snap = Snapping::get(ui.ctx());
                    if snap.shape
                        && !ui.input(|i| i.modifiers.shift)
                        && surface.cut.is_none()
                        && let Geometry::Solid(mesh) = surface.geometry.as_ref()
                    {
                        let pixel = camera.focus_and_span().1 / f64::from(rect.height());
                        measure::feature(
                            mesh,
                            surface.topology.get_or_insert_with(|| measure::Topology::new(mesh)),
                            h,
                            7. * pixel,
                        )
                    } else {
                        measure::Pick::point(h)
                    }
                });
                if self.start.is_none() || self.end.is_some() || selection.is_none() {
                    self.start = selection;
                    self.end = None;
                } else {
                    self.end = selection;
                }
            }
            ui.ctx().request_repaint();
        }
        let projection = camera.matrix(size).map(|m| (glam::DMat4::from_cols_array_2d(&m), rect));
        if self.projection != projection {
            self.hover_pick = None;
        }
        self.projection = projection;
        if pick
            && !measure
            && !response.dragged()
            && let Some(pos) = response.hover_pos()
        {
            if surface.cut.is_some() || self.hover_pick.is_none_or(|(last, _)| last != pos) {
                let pixel = (pos - rect.min) * scale;
                let hit = if let Geometry::Solid(mesh) = surface.geometry.as_ref() {
                    surface
                        .pick(*camera, [pixel.x.into(), pixel.y.into()], size)
                        .and_then(|h| SurfaceHit::from_hit(mesh, h))
                } else {
                    None
                };
                self.hover_pick = Some((pos, hit));
            }
        } else {
            self.hover_pick = None;
        }
        let display = tool.as_deref_mut().and_then(|t| t.draft()).unwrap_or(surface);
        let bounds = display.bounds;
        if display.pass.style() != self.options.style
            && let Geometry::Solid(mesh) = display.geometry.as_ref()
        {
            display.pass.set_style(self.options.style, &edges(mesh, self.options.style));
        }
        display.pass.set_material(self.options.material);
        let scene = Scene {
            camera: *camera,
            size,
            bed: self.bed,
            options: self.options,
            floor: bounds.min[2],
            dark: ui.visuals().dark_mode,
        };
        let background =
            if scene.dark { egui::Color32::from_rgb(43, 50, 59) } else { egui::Color32::from_rgb(221, 226, 232) };
        ui.painter().rect_filled(rect, 0., background);
        scene.paint(ui, rect, &display.pass);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.picture = Some(picture::Picture { pass: display.pass.clone(), scene, scale, background });
        }
        let flat = display.summary.as_ref().is_some_and(|(_, f)| *f);
        let reading = if let Some(first) = self.start {
            Some(first.reading(self.end))
        } else if let Some((text, _)) = &display.summary {
            Some(measure::Reading {
                text: if measure {
                    if surface.cut.is_some() {
                        "Click two points to measure".into()
                    } else {
                        "Click a corner, edge or face".into()
                    }
                } else {
                    text.clone()
                },
                ..Default::default()
            })
        } else {
            None
        };
        if let Some(tool) = tool {
            tool.paint(ui, &response, surface, camera, size);
        }
        if let Some(reading) = reading {
            let mut panel = frame;
            if rect != frame {
                panel.min.x = rect.max.x;
            }
            readout::draw(ui, panel, *camera, size, &reading, bounds, flat);
        }
        if rect.width() > 128. && rect.height() > 123. && self.options.show(ui, frame, camera, size) {
            self.pending_log_zoom = 0.;
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_panes_leave_room_for_overlays_and_preserve_wheel_zoom() {
        let size = [390, 387];
        let mut camera = Camera::fit([0.; 3], [63.2, 43.2, 43.2], size).unwrap();
        let scale = overlay_scale(egui::vec2(390., 387.));
        assert!((0.58..0.60).contains(&scale));
        camera.set_projection_scale(scale);
        camera.zoom_at(1.3, [0.1, 0.2]);
        let before = camera.focus_and_span();
        camera.set_projection_scale(overlay_scale(egui::vec2(402., 727.)));
        assert!(camera.focus_and_span().1 < before.1);
        camera.set_projection_scale(scale);
        assert_eq!(camera.focus_and_span(), before);
    }
    #[test]
    fn compact_part_editor_reserves_space_for_the_compass_and_dimensions() {
        let frame = egui::Rect::from_min_size(egui::pos2(336., 232.), egui::vec2(436., 320.));
        let model = model_rect(frame, true);
        assert!(frame.contains_rect(model));
        assert_eq!(model.right(), frame.right() - 150.);
        assert_eq!(model.center().y, frame.center().y);
        assert_eq!(model_rect(frame, false), frame);
    }
    #[test]
    fn invalid_zoom_speed_does_not_start_an_animation() {
        let mut view = SolidView { camera: Camera::fit([-1.; 3], [1.; 3], [800, 600]), ..Default::default() };
        view.options.zoom_speed = f64::NAN;
        assert!(!view.advance_zoom(0., 0.016));
        assert!(view.advance_zoom(50., 0.016));
        assert!(view.pending_log_zoom.is_finite());
    }
    #[test]
    fn reversing_the_wheel_cancels_pending_zoom() {
        let size = [800, 600];
        let mut camera = Camera::fit([-1.; 3], [1.; 3], size).unwrap();
        camera.set_orthographic(true);
        let mut view = SolidView { camera: Some(camera), ..Default::default() };
        assert!(view.advance_zoom(75., 0.016));
        assert!(view.advance_zoom(-75., 0.016));
        for _ in 0..60 {
            view.advance_zoom(0., 0.016);
        }
        assert_eq!(view.pending_log_zoom, 0.);
        let scale = |c: Camera| c.matrix(size).unwrap()[0][0];
        assert!((scale(camera) - scale(view.camera.unwrap())).abs() < 1e-10);
    }
    #[test]
    fn wheel_eases_to_the_same_scale_at_different_refresh_rates() {
        for hz in [30., 60., 144.] {
            let size = [800, 600];
            let camera = Camera::fit([-1.; 3], [1.; 3], size).unwrap();
            let mut view = SolidView { camera: Some(camera), ..Default::default() };
            let mut target = camera;
            target.zoom(0.3_f64.exp());
            // Perspective zoom changes clip W at the model center, not the lens.
            let scale = |c: Camera| {
                let matrix = c.matrix(size).unwrap();
                matrix[0][0] / matrix[3][3]
            };
            let end = scale(target);
            let mut prev = scale(camera);
            let mut settled = false;
            for frame in 0..(hz as usize) {
                let moving = view.advance_zoom(if frame == 0 { 100. } else { 0. }, 1. / hz);
                let current = scale(view.camera.unwrap());
                if frame == 0 {
                    assert!(current > prev && current < end, "wheel jumped to final scale");
                }
                assert!(current >= prev && current <= end + 1e-10);
                prev = current;
                if !moving {
                    settled = true;
                    break;
                }
            }
            assert!(settled && (prev - end).abs() < 1e-10);
        }
    }
}

#[test]
fn outlines_skip_flat_diagonals_for_both_windings() {
    for second in [[0, 2, 3], [0, 3, 2]] {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2], second],
            ..Default::default()
        };
        assert_eq!(edges(&mesh, Style::Outlines).len(), 4);
        assert_eq!(edges(&mesh, Style::Wireframe).len(), 5);
    }
}

#[test]
fn pick_normal_uses_the_nearest_triangle_and_its_winding() {
    let mesh = Mesh {
        vertices: vec![[-2., -2., 0.], [2., -2., 0.], [0., 2., 0.], [-2., -2., 1.], [2., -2., 1.], [0., 2., 1.]],
        triangles: vec![[2, 1, 0], [3, 4, 5]],
        ..Default::default()
    };
    let size = [640, 480];
    let camera = Camera::fit([-2., -2., 0.], [2., 2., 1.], size).unwrap();
    let hit = camera.pick([320., 240.], size, triangles(&mesh)).unwrap();
    let face = SurfaceHit::from_hit(&mesh, hit).unwrap();
    assert_eq!(face.normal, [0., 0., 1.]);
    assert!((face.point[2] - 1.).abs() < 1e-6);
    assert_eq!(face_normal(&mesh, 0), [0., 0., -1.]);
}
