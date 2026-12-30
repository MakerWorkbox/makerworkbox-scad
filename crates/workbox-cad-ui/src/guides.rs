use egui::{Color32, Painter, Rect, Stroke, vec2};
use workbox_viewport::Camera;

pub(super) fn bed(painter: &Painter, rect: Rect, camera: Camera, size: [u32; 2], [w, d]: [f64; 2], dark: bool) {
    let Some(m) = camera.matrix(size) else { return };
    let paint = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let vertices = [[0., 0.], [w, 0.], [w, d], [0., d], [0., 0.]].map(|[x, y]| {
        let col = |i: usize| m[0][i] * x + m[1][i] * y + m[3][i];
        [col(0), col(1), col(3)]
    });
    let color = if dark { Color32::from_rgb(142, 218, 192) } else { Color32::from_rgb(12, 109, 85) };
    for edge in vertices.windows(2) {
        if let Some(points) = clip(edge[0], edge[1]) {
            paint.line_segment(
                points.map(|[x, y, w]| {
                    rect.center() + vec2((x / w) as f32 * rect.width() * 0.5, -(y / w) as f32 * rect.height() * 0.5)
                }),
                Stroke::new(1.6, color),
            );
        }
    }
}

pub(super) fn spacing(mm_per_point: f64) -> (f64, f64, f32) {
    // Choose a 1/2/5 step near 24 logical pixels, independent of monitor scale.
    let ideal = (mm_per_point * 24.).max(1e-6);
    let base = 10_f64.powf(ideal.log10().floor());
    // Crossfade neighboring scales over a short zoom interval. Each grid stays
    // registered to the world origin, including when the camera pans.
    let ratio = ideal / base;
    let (fine, coarse, midpoint) = if ratio < 2. {
        (1., 2., 1.6)
    } else if ratio < 5. {
        (2., 5., 3.5)
    } else {
        (5., 10., 7.5)
    };
    let t = ((ratio / midpoint - 0.86) / 0.28).clamp(0., 1.) as f32;
    let blend = t * t * (3. - 2. * t);
    (fine * base, coarse * base, blend)
}

pub(super) fn grid(painter: &Painter, rect: Rect, camera: Camera, size: [u32; 2], floor: f64, dark: bool) {
    let Some(m) = camera.matrix(size) else { return };
    let line = if dark { Color32::from_rgb(65, 74, 85) } else { Color32::from_rgb(195, 203, 213) };
    let strong = if dark { Color32::from_rgb(88, 99, 113) } else { Color32::from_rgb(169, 180, 192) };
    let (center, extent) = camera.focus_and_span();
    let pixel = extent / f64::from(rect.height());
    let snap = super::Snapping::get(painter.ctx());
    let (fine, coarse, blend) = if snap.grid && snap.mm > 0. {
        // At low zoom draw every nth snap line to avoid a solid wash of ink.
        let required = (pixel * 13. / snap.mm).max(1.);
        let base = 10_f64.powf(required.log10().floor());
        let multiple = [1., 2., 5., 10.].into_iter().find(|n| base * n >= required).unwrap_or(10.);
        let interval = snap.mm * base * multiple;
        (interval, interval, 0.)
    } else {
        spacing(pixel)
    };
    let point = |x: f64, y: f64| {
        let col = |i: usize| m[0][i] * x + m[1][i] * y + m[2][i] * floor + m[3][i];
        [col(0), col(1), col(3)]
    };
    let project = |[x, y, w]: [f64; 3]| {
        rect.center() + vec2((x / w) as f32 * rect.width() * 0.5, -(y / w) as f32 * rect.height() * 0.5)
    };
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    for (step, opacity) in [(fine, 1. - blend), (coarse, blend)] {
        if opacity <= 0. {
            continue;
        }
        let radius = (extent * 2.5 * f64::from(rect.aspect_ratio().max(1.))).min(step * 210.);
        let line = line.gamma_multiply(opacity);
        let strong = strong.gamma_multiply(opacity);
        for axis in 0..2 {
            let mid = (center[axis] / step).round();
            let count = (radius / step).ceil() as i32;
            for n in -count..=count {
                let value = (mid + f64::from(n)) * step;
                let end = |offset| {
                    if axis == 0 { point(value, center[1] + offset) } else { point(center[0] + offset, value) }
                };
                if let Some([a, b]) = clip(end(-radius), end(radius)) {
                    let color = if (mid + f64::from(n)) % 5. == 0. { strong } else { line };
                    painter.line_segment([project(a), project(b)], Stroke::new(1., color));
                }
            }
        }
    }
}

// Clip in homogeneous coordinates before dividing by depth.
fn clip(mut a: [f64; 3], mut b: [f64; 3]) -> Option<[[f64; 3]; 2]> {
    for (axis, sign) in [(0, 1.), (0, -1.), (1, 1.), (1, -1.)] {
        let da = a[2] + sign * a[axis];
        let db = b[2] + sign * b[axis];
        if da < 0. && db < 0. {
            return None;
        }
        if (da < 0.) != (db < 0.) {
            let p = std::array::from_fn(|i| a[i] + da / (da - db) * (b[i] - a[i]));
            if da < 0. {
                a = p;
            } else {
                b = p;
            }
        }
    }
    (a[2] > 0. && b[2] > 0.).then_some([a, b])
}

#[test]
fn clip_keeps_visible_segment_across_eye_plane() {
    let [a, b] = clip([-2., 0., -1.], [0., 0., 1.]).unwrap();
    assert!(a[2] > 0. && (a[0] / a[2] + 1.).abs() < 1e-9);
    assert_eq!(b, [0., 0., 1.]);
}

pub(super) fn axes(painter: &Painter, rect: Rect, camera: Camera, size: [u32; 2]) {
    let Some(m) = camera.matrix(size) else {
        return;
    };
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    for (axis, color) in
        [Color32::from_rgb(209, 75, 75), Color32::from_rgb(63, 154, 83), Color32::from_rgb(74, 116, 216)]
            .into_iter()
            .enumerate()
    {
        let (center, span) = camera.focus_and_span();
        let extent = span * 4. * f64::from(rect.aspect_ratio().max(1.));
        let point = |d: f64| [0, 1, 3].map(|i| m[axis][i] * d + m[3][i]);
        let project = |[x, y, w]: [f64; 3]| {
            rect.center() + vec2((x / w) as f32 * rect.width() / 2., -(y / w) as f32 * rect.height() / 2.)
        };
        if let Some([a, b]) = clip(point(center[axis] - extent), point(center[axis] + extent)) {
            painter.line_segment([project(a), project(b)], Stroke::new(1., color.gamma_multiply(0.75)));
        }
    }
}
