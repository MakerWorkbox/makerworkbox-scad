//! Z-up, millimeter viewport shared by the native and browser editors.
use glam::{DMat4, DQuat, DVec2, DVec3, EulerRot};

/// Positions are in model coordinates. Pixel coordinates start at the upper left.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    center: DVec3,
    model_center: DVec3,
    pitch: f64,
    yaw: f64,
    distance: f64,
    radius: f64,
    orthographic: bool,
    projection_scale: f64,
    follows_model: bool,
}

const HALF_FOV: f64 = 11.25_f64.to_radians();

impl Camera {
    /// Fit a bounding sphere using the SCAD default orientation and field of view.
    pub fn fit(min: [f64; 3], max: [f64; 3], size: [u32; 2]) -> Option<Self> {
        let (min, max) = (DVec3::from(min), DVec3::from(max));
        if !min.cmple(max).all() || !min.is_finite() || !max.is_finite() {
            return None;
        }
        let radius = ((max - min).length() * 0.5).max(0.001);
        let distance = radius * 1.02 / HALF_FOV.sin() / aspect(size)?.min(1.0);
        if !distance.is_finite() {
            return None;
        }
        Some(Self {
            model_center: min + (max - min) * 0.5,
            center: min + (max - min) * 0.5,
            pitch: 55f64.to_radians(),
            yaw: 25f64.to_radians(),
            distance,
            radius,
            orthographic: false,
            projection_scale: 1.,
            follows_model: true,
        })
    }

    /// Recompute clipping after a model edit without moving the viewer.
    pub fn with_bounds(self, min: [f64; 3], max: [f64; 3]) -> Option<Self> {
        let bounds = Self::fit(min, max, [1, 1])?;
        Some(Self { model_center: bounds.model_center, radius: bounds.radius, ..self })
    }

    fn rotation(self) -> DQuat {
        DQuat::from_euler(EulerRot::ZYX, self.yaw, 0.0, self.pitch)
    }

    /// Reserve space around a model for editing handles without changing the user's zoom.
    pub fn set_projection_scale(&mut self, scale: f64) {
        if scale.is_finite() && scale > 0. {
            self.projection_scale = scale;
        }
    }

    /// Target and vertical span at the target, in millimeters.
    pub fn focus_and_span(self) -> ([f64; 3], f64) {
        (self.center.to_array(), 2. * self.distance * HALF_FOV.tan() / self.projection_scale)
    }

    /// World axes in camera coordinates, for the orientation indicator.
    pub fn view_axes(self) -> [[f64; 3]; 3] {
        DVec3::AXES.map(|axis| (self.rotation().inverse() * axis).to_array())
    }

    pub fn look(&mut self, pitch: f64, yaw: f64) {
        if pitch.is_finite() && yaw.is_finite() {
            self.pitch = pitch.clamp(0., 180.).to_radians();
            self.yaw = yaw.rem_euclid(360.).to_radians();
        }
    }

    /// Frame a surface at an oblique angle, keeping the whole model's clip bounds.
    pub fn face(&mut self, min: [f64; 3], max: [f64; 3], facing: [f64; 3], size: [u32; 2]) {
        let Some(region) = Self::fit(min, max, size) else { return };
        let [x, y, z] = facing;
        if !DVec3::from(facing).is_finite() {
            return;
        }
        if x.hypot(y) > 0.1 {
            self.yaw = x.atan2(-y);
        }
        let tilt = z.clamp(-1., 1.).acos().to_degrees();
        self.pitch = if tilt > 91. { tilt.clamp(110., 145.) } else { tilt.clamp(35., 70.) }.to_radians();
        self.center = region.center;
        self.follows_model = false;
        self.distance = region.radius.max(self.radius / 3.) * 1.08 / HALF_FOV.sin() / aspect(size).unwrap().min(1.);
    }

    /// Align the camera with the local axes of a drawing plane.
    pub fn straight(&mut self, min: [f64; 3], max: [f64; 3], rotation: [f64; 3], size: [u32; 2]) {
        if let Some(region) = Self::fit(min, max, size) {
            self.look(rotation[0], rotation[2]);
            self.center = region.center;
            self.follows_model = false;
            self.distance = region.radius.max(0.01) * 1.08 / HALF_FOV.sin() / aspect(size).unwrap().min(1.);
        }
    }

    pub fn reverse(&mut self) {
        if !(5_f64.to_radians()..=175_f64.to_radians()).contains(&self.pitch) {
            self.pitch = std::f64::consts::PI - self.pitch;
        } else {
            self.orbit([std::f64::consts::PI, 0.]);
        }
    }

    /// Update a fitted view after a model or panel resize. Leave intentional
    /// close-ups and off-center compositions alone until the next explicit fit.
    pub fn follow_model(&mut self, size: [u32; 2]) {
        if self.follows_model {
            self.refit(size);
        }
    }

    /// Center and fit at the current orientation.
    pub fn refit(&mut self, size: [u32; 2]) {
        if let Some(aspect) = aspect(size) {
            self.follows_model = true;
            self.center = self.model_center;
            self.distance = self.radius * 1.02 / HALF_FOV.sin() / aspect.min(1.);
        }
    }

    pub fn set_orthographic(&mut self, enabled: bool) {
        self.orthographic = enabled;
    }

    pub fn orbit(&mut self, delta_radians: [f64; 2]) {
        let [dx, dy] = delta_radians;
        if dx.is_finite() && dy.is_finite() {
            self.yaw = (self.yaw + dx).rem_euclid(std::f64::consts::TAU);
            self.pitch = (self.pitch + dy).clamp(0.0, std::f64::consts::PI);
        }
    }

    pub fn pan(&mut self, delta_pixels: [f64; 2], height: u32) {
        let delta = DVec2::from(delta_pixels);
        if height == 0 || !delta.is_finite() {
            return;
        }
        let offset = DVec3::new(-delta.x, delta.y, 0.0) * (self.focus_and_span().1 / f64::from(height));
        let next = self.center + self.rotation() * offset;
        if next.is_finite() && next != self.center {
            self.follows_model = false;
            self.center = next;
        }
    }

    /// Values above one magnify the view.
    pub fn zoom(&mut self, factor: f64) {
        if factor.is_finite() && factor > 0.0 && factor != 1.0 {
            self.follows_model = false;
            self.distance = (self.distance / factor).clamp(self.radius * 0.001, self.radius * 1e6);
        }
    }

    /// Keep a point on the target plane fixed. Offset is measured from the
    /// viewport center in viewport heights, with positive Y pointing down.
    pub fn zoom_at(&mut self, factor: f64, offset: [f64; 2]) {
        let before = self.distance;
        self.zoom(factor);
        let shift = 1. - before / self.distance;
        self.pan(offset.map(|n| n * shift), 1);
    }

    /// Column-major world-to-clip transform with WebGPU depth in [0, 1].
    pub fn matrix(self, size: [u32; 2]) -> Option<[[f64; 4]; 4]> {
        let aspect = aspect(size)?;
        let rotation = self.rotation();
        let eye = self.center + rotation * DVec3::Z * self.distance;
        let view = DMat4::from_rotation_translation(rotation, eye).inverse();
        let depth = -view.transform_point3(self.model_center).z;
        let near = depth - self.radius * 1.1;
        let far = depth + self.radius * 1.1;
        let projection = if self.orthographic {
            let h = self.focus_and_span().1 / 2.;
            glam::dcamera::rh::proj::directx::orthographic(-h * aspect, h * aspect, -h, h, near, far)
        } else {
            glam::dcamera::rh::proj::directx::perspective(
                (HALF_FOV.tan() / self.projection_scale).atan() * 2.0,
                aspect,
                near.max(self.distance * 0.001),
                far.max(self.distance * 0.002),
            )
        };
        Some((projection * view).to_cols_array_2d())
    }

    /// Return the nearest visible intersection. Input triangles may use either winding.
    pub fn pick(self, pixel: [f64; 2], size: [u32; 2], triangles: impl IntoIterator<Item = Triangle>) -> Option<Hit> {
        self.pick_where(pixel, size, triangles, |_| true)
    }

    /// Reject hidden intersections before comparing depths, including triangles
    /// that straddle the clipping plane.
    pub fn pick_where(
        self,
        pixel: [f64; 2],
        size: [u32; 2],
        triangles: impl IntoIterator<Item = Triangle>,
        visible: impl Fn(&Hit) -> bool,
    ) -> Option<Hit> {
        let inverse = DMat4::from_cols_array_2d(&self.matrix(size)?).inverse();
        let [x, y] = pixel;
        let [w, h] = size.map(f64::from);
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return None;
        }
        let unproject = |z| inverse.project_point3(DVec3::new(2.0 * x / w - 1.0, 1.0 - 2.0 * y / h, z));
        let start = unproject(0.0);
        let segment = unproject(1.0) - start;
        let ray = segment.try_normalize()?;
        let mut closest = None;
        let mut limit = segment.length();
        for triangle in triangles {
            let [a, b, c] = triangle.vertices.map(DVec3::from);
            let (ab, ac) = (b - a, c - a);
            let p = ray.cross(ac);
            let det = ab.dot(p);
            if det.abs() <= 1e-12 * ab.length() * ac.length() {
                continue;
            }
            let t = start - a;
            let u = t.dot(p) / det;
            let q = t.cross(ab);
            let v = ray.dot(q) / det;
            let distance = ac.dot(q) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..limit).contains(&distance) {
                let hit = Hit { part: triangle.part, point: (start + distance * ray).to_array() };
                if !visible(&hit) {
                    continue;
                }
                closest = Some(hit);
                limit = distance;
            }
        }
        closest
    }
}

fn aspect([w, h]: [u32; 2]) -> Option<f64> {
    if w == 0 || h == 0 {
        return None;
    }
    Some(f64::from(w) / f64::from(h))
}

pub struct Triangle {
    pub part: u64,
    pub vertices: [[f64; 3]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub part: u64,
    pub point: [f64; 3],
}

impl Hit {
    pub fn distance_mm(self, other: Self) -> f64 {
        DVec3::from(self.point).distance(other.point.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SIZE: [u32; 2] = [640, 480];
    fn face(part: u64, z: f64) -> Triangle {
        Triangle { part, vertices: [[-5., -5., z], [5., -5., z], [0., 5., z]] }
    }

    #[test]
    fn pick_nearest_and_measure_in_both_projections() {
        for ortho in [true, false] {
            let mut camera = Camera::fit([-5.; 3], [5.; 3], SIZE).unwrap();
            camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
            camera.set_orthographic(ortho);
            camera.zoom(1.5);
            camera.pan([20., 10.], 480);
            let pick = |faces| camera.pick([340., 250.], SIZE, faces).unwrap();
            let front = pick([face(7, 3.), face(4, 0.)]);
            let back = pick([face(4, 0.), face(3, -1.)]);
            assert_eq!(front.part, 7);
            assert_eq!(back.part, 4);
            // Away from center, the perspective ray crosses the planes at an angle.
            let slope = 20f64.hypot(10.) * HALF_FOV.tan() / 240.;
            let expected = if ortho { 3. } else { 3. * slope.hypot(1.) };
            assert!((front.distance_mm(back) - expected).abs() < 1e-8);
            assert!(DVec3::from(back.point).length() < 1e-8);
            assert!(camera.pick([0., 0.], SIZE, [face(1, 0.)]).is_none());
        }
    }

    #[test]
    fn handle_padding_matches_camera_scale_in_both_projections() {
        for ortho in [true, false] {
            let size = [400, 400];
            let mut c = Camera::fit([-1.; 3], [1.; 3], size).unwrap();
            c.set_orthographic(ortho);
            let m = c.matrix(size).unwrap();
            let span = c.focus_and_span().1;
            c.set_projection_scale(0.8);
            assert!((c.matrix(size).unwrap()[0][0] / m[0][0] - 0.8).abs() < 1e-9);
            assert!((c.focus_and_span().1 * 0.8 - span).abs() < 1e-9);
            c.pan([40., 0.], 400);
            assert!((c.center.length() - span / 8.).abs() < 1e-9);
        }
    }
    #[test]
    fn fit_contains_every_corner_at_any_aspect() {
        for size in [[960, 320], [320, 960]] {
            let camera = Camera::fit([-4.; 3], [4.; 3], size).unwrap();
            let m = DMat4::from_cols_array_2d(&camera.matrix(size).unwrap());
            for i in 0..8 {
                let corner = DVec3::from_array(std::array::from_fn(|k| if i & (1 << k) != 0 { 4. } else { -4. }));
                let ndc = m.project_point3(corner);
                assert!(ndc.x.abs() < 1. && ndc.y.abs() < 1. && (0.0..=1.0).contains(&ndc.z));
            }
        }
    }

    #[test]
    fn pan_then_orbit_keeps_the_model_in_depth_range() {
        for ortho in [true, false] {
            let mut camera = Camera::fit([-5.; 3], [5.; 3], SIZE).unwrap();
            camera.set_orthographic(ortho);
            camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
            camera.pan([-800., 0.], 480);
            camera.orbit([90f64.to_radians(), 90f64.to_radians()]);
            let matrix = DMat4::from_cols_array_2d(&camera.matrix(SIZE).unwrap());
            let origin = matrix.project_point3(DVec3::ZERO);
            assert!((0.0..=1.0).contains(&origin.z));
        }
    }

    #[test]
    fn equal_depth_matches_less_depth_test() {
        let camera = Camera::fit([-5.; 3], [5.; 3], SIZE).unwrap();
        assert_eq!(camera.pick([320., 240.], SIZE, [face(8, 0.), face(3, 0.)]).unwrap().part, 8);
    }

    #[test]
    fn fitted_scad_model_tracks_slider_and_pane_changes_without_resetting_orbit() {
        for ortho in [false, true] {
            let mut c = Camera::fit([0.; 3], [63.2, 43.2, 43.2], [402, 727]).unwrap();
            c.set_orthographic(ortho);
            c.orbit([0.2, -0.3]);
            let axes = c.view_axes();
            for size in [[402, 727], [300, 760], [1024, 576]] {
                for width in [93.2, 203.2, 23.2] {
                    let max = [width, 43.2, 43.2];
                    c = c.with_bounds([0.; 3], max).unwrap();
                    c.follow_model(size);
                    assert_eq!(axes, c.view_axes());
                    assert_eq!(c.focus_and_span().0, max.map(|v| v / 2.));
                    let m = DMat4::from_cols_array_2d(&c.matrix(size).unwrap());
                    for i in 0..8 {
                        let p = DVec3::from_array(std::array::from_fn(|k| if i & (1 << k) != 0 { max[k] } else { 0. }));
                        let ndc = m.project_point3(p);
                        assert!(ndc.x.abs() < 1. && ndc.y.abs() < 1. && (0.0..=1.0).contains(&ndc.z));
                    }
                    c.follow_model(size);
                    assert_eq!(m, DMat4::from_cols_array_2d(&c.matrix(size).unwrap()));
                }
            }
        }
    }

    #[test]
    fn manual_framing_survives_edits_until_fit() {
        for action in 0..4 {
            let mut c = Camera::fit([-10.; 3], [10.; 3], SIZE).unwrap();
            match action {
                0 => c.zoom_at(2., [0., 0.]),
                1 => c.pan([40., 0.], SIZE[1]),
                2 => c.face([0.; 3], [1.; 3], [0., 0., 1.], SIZE),
                _ => c.straight([0.; 3], [1.; 3], [0.; 3], SIZE),
            }
            let before = c.focus_and_span();
            c = c.with_bounds([-10.; 3], [20.; 3]).unwrap();
            c.follow_model([320, 960]);
            assert_eq!(before, c.focus_and_span());
            c.refit(SIZE);
            c = c.with_bounds([-10.; 3], [14.; 3]).unwrap();
            c.follow_model(SIZE);
            assert_eq!(c.focus_and_span().0, [2.; 3]);
        }
    }

    #[test]
    fn editing_the_solid_updates_depth_without_zooming() {
        let mut camera = Camera::fit([-1.; 3], [1.; 3], SIZE).unwrap();
        camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
        let edited = camera.with_bounds([-1., -1., -8.], [1.; 3]).unwrap();
        assert_eq!(camera.distance, edited.distance);
        assert!(camera.pick([320., 240.], SIZE, [face(1, -8.)]).is_none());
        assert!(edited.pick([320., 240.], SIZE, [face(1, -8.)]).is_some());
    }

    #[test]
    fn reject_invalid_inputs() {
        assert!(Camera::fit([1.; 3], [0.; 3], SIZE).is_none());
        assert!(Camera::fit([0.; 3], [f64::NAN; 3], SIZE).is_none());
        assert!(Camera::fit([0.; 3], [0.; 3], [0, 10]).is_none());
    }
}

#[test]
fn reverse_preserves_zoom_and_flips_poles() {
    let mut c = Camera::fit([-1.; 3], [1.; 3], [640, 480]).unwrap();
    c.zoom(2.);
    let focus = c.focus_and_span();
    c.look(90., 0.);
    c.reverse();
    assert!(c.view_axes()[1][2] > 0.999);
    c.look(0., 0.);
    c.reverse();
    assert!(c.view_axes()[2][2] < -0.999);
    c.reverse();
    assert!(c.view_axes()[2][2] > 0.999);
    assert_eq!(c.focus_and_span(), focus);
    c.refit([640, 480]);
    assert!(c.view_axes()[2][2] > 0.999);
    assert_eq!(c.focus_and_span().1, 2. * focus.1);
}

#[test]
fn zoom_preserves_off_center_focus_in_both_projections() {
    let size = [1200, 600];
    for ortho in [false, true] {
        let mut c = Camera::fit([-5.; 3], [5.; 3], size).unwrap();
        c.set_orthographic(ortho);
        c.pan([75., -20.], size[1]);
        let focus = c.center + c.rotation() * DVec3::new(1., 0.5, 0.) * c.distance * HALF_FOV.tan();
        for factor in [1.3, 0.8, 1e10, 2.] {
            c.zoom_at(factor, [0.5, -0.25]);
            let clip = DMat4::from_cols_array_2d(&c.matrix(size).unwrap()).project_point3(focus);
            assert!((clip.x - 0.5).abs() < 1e-8 && (clip.y - 0.5).abs() < 1e-8, "{clip:?}");
        }
    }
}

#[test]
fn face_finding_keeps_context_and_home_bounds() {
    for size in [[320, 600], [1200, 600]] {
        let mut c = Camera::fit([-10.; 3], [10.; 3], size).unwrap();
        let original = c.focus_and_span();
        c.face([4., 0., 0.], [6., 2., 2.], [1., 0., 0.], size);
        assert_eq!(c.focus_and_span().0, [5., 1., 1.]);
        assert!((c.focus_and_span().1 / original.1 - 1.08 / 3. / 1.02).abs() < 1e-8);
        assert!(c.view_axes()[0][2] > 0.9);
        let yaw = c.yaw;
        c.face([0.; 3], [0.; 3], [0., 0., -1.], size);
        assert_eq!(c.yaw, yaw);
        assert!(c.view_axes()[2][2] < -0.8);
        c.refit(size);
        assert_eq!(c.focus_and_span(), original);
    }
}
