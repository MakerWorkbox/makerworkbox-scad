//! SCAD dimensions and measurement labels in logical viewport coordinates.
use super::*;
use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, vec2};
use glam::DVec3 as V;
use measure::Reading;

const AXES: [Color32; 3] =
    [Color32::from_rgb(209, 75, 75), Color32::from_rgb(63, 154, 83), Color32::from_rgb(74, 116, 216)];
const BG: Color32 = Color32::from_rgb(16, 20, 26);
const GOLD: Color32 = Color32::from_rgb(240, 198, 90);
const GRAY: Color32 = Color32::from_rgb(85, 96, 110);

pub(super) fn summary(geometry: &Geometry) -> String {
    match geometry {
        Geometry::Solid(mesh) => {
            let v = mesh.volume().abs();
            let volume = if v >= 1000. { format!("{:.2} cm³", v / 1000.) } else { format!("{v:.1} mm³") };
            let mut count = mesh.triangles.len().to_string();
            let mut i = count.len();
            while i > 3 {
                i -= 3;
                count.insert(i, ',');
            }
            format!("{volume}, {count} triangles")
        }
        Geometry::Flat(shape) => format!("{:.1} mm², flat", shape.area()),
    }
}

fn panel(p: &Painter, rect: Rect, reading: &Reading, size: [f64; 3], flat: bool) -> Rect {
    let mut values = reading.point.map(|p| p.to_array()).unwrap_or(size);
    let mut more = Vec::new();
    if let Some([a, b]) = reading.between {
        values = (a - b).abs().to_array();
        more.push(("Dist", format!("{:.2} mm", a.distance(b))));
    }
    if let Some(d) = reading.diameter {
        more.push(("Dia", format!("{d:.2} mm")));
    }
    if let Some(a) = reading.angle {
        more.push(("Angle", format!("{a:.2}°")));
    }
    let mut rows = Vec::new();
    for i in 0..3 {
        let value = if flat && i == 2 && reading.point.is_none() && reading.between.is_none() {
            "—".into()
        } else {
            format!("{:.2} mm", values[i])
        };
        rows.push((["X", "Y", "Z"][i], AXES[i], value));
    }
    for (label, value) in more {
        rows.push((label, GRAY, value));
    }
    let available = (rect.width() - 16.).max(130.);
    let text =
        p.layout(reading.text.clone(), FontId::proportional(12.), Color32::from_rgb(185, 196, 207), available - 20.);
    let w = rows
        .iter()
        .map(|(_, _, s)| s.len() as f32 * 10. + 63.)
        .fold(130., f32::max)
        .max(text.size().x + 20.)
        .min(available);
    // In short viewports, prioritize the measured values over the caption.
    let compact = rect.height() < 440.;
    let pitch = if compact { 18. } else { 21. };
    let row_height = rows.len() as f32 * pitch + if compact { 8. } else { 12. };
    let caption = row_height + text.size().y + 6. <= rect.height() - 8.;
    let h = row_height + if caption { text.size().y + 6. } else { 0. };
    let max = rect.max - vec2(8., 8.);
    let area = Rect::from_min_max(max - vec2(w, h), max);
    p.rect_filled(area, 5., BG);
    for (i, (name, color, value)) in rows.into_iter().enumerate() {
        let y = area.top() + if compact { 13. } else { 17. } + pitch * i as f32;
        let tag = Rect::from_min_size(egui::pos2(area.left() + 9., y - 8.), vec2(if i < 3 { 17. } else { 36. }, 16.));
        p.rect_filled(tag, 2., color);
        p.text(tag.center(), Align2::CENTER_CENTER, name, FontId::proportional(12.), Color32::WHITE);
        let font_size = 16_f32.min((w - 55.) / (value.len() as f32 * 0.61));
        p.text(egui::pos2(max.x - 9., y), Align2::RIGHT_CENTER, value, FontId::monospace(font_size), GOLD);
    }
    if caption {
        p.galley(max - vec2(text.size().x + 9., text.size().y + 6.), text, Color32::WHITE);
    }
    area
}

fn legs(a: V, b: V) -> [[V; 2]; 3] {
    let x = V::new(b.x, a.y, a.z);
    let y = V::new(b.x, b.y, a.z);
    [[a, x], [x, y], [y, b]]
}

pub(super) fn draw(ui: &Ui, rect: Rect, camera: Camera, size: [u32; 2], reading: &Reading, bounds: Bounds, flat: bool) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let area = panel(&painter, rect, reading, bounds.size(), flat);
    let Some(matrix) = camera.matrix(size) else { return };
    let project = |v: V| {
        let f = |i: usize| matrix[0][i] * v.x + matrix[1][i] * v.y + matrix[2][i] * v.z + matrix[3][i];
        let w = f(3);
        (w > 1e-9).then(|| {
            rect.center() + vec2((f(0) / w) as f32 * rect.width() / 2., -(f(1) / w) as f32 * rect.height() / 2.)
        })
    };
    let dot = |v: V| {
        if let Some(point) = project(v)
            && !area.contains(point)
        {
            painter.circle(point, 4., Color32::WHITE, Stroke::new(1.5, BG));
        }
    };
    if let Some(point) = reading.point {
        dot(point);
    }
    let Some([a, b]) = reading.between else { return };
    let steps = legs(a, b);
    let diagonal = steps.iter().filter(|[a, b]| a.distance(*b) > 0.0005).count() > 1;
    let mut occupied = vec![area, Rect::from_min_size(rect.right_top() - vec2(130., 0.), vec2(130., 125.))];
    let mut labels = Vec::new();
    for (i, [from, to]) in steps.into_iter().chain(diagonal.then_some([a, b])).enumerate() {
        let length = from.distance(to);
        if length < 0.0005 {
            continue;
        }
        let (Some(x), Some(y)) = (project(from), project(to)) else { continue };
        let color = AXES.get(i).copied().unwrap_or(Color32::WHITE);
        painter.line_segment([x, y], Stroke::new(4., BG));
        painter.line_segment([x, y], Stroke::new(2.5, color));
        if i < 3 && x.distance(y) < 34. {
            continue;
        }
        let value = format!("{}{length:.2}", ["X ", "Y ", "Z ", ""][i]);
        let label = painter.layout_no_wrap(value, FontId::monospace(12.), Color32::WHITE);
        for offset in [0., -20., 20., -40., 40., -60., 60.] {
            let r = Rect::from_center_size(x.lerp(y, 0.5) + vec2(0., offset), label.size() + vec2(10., 4.));
            if rect.contains_rect(r) && !occupied.iter().any(|area| area.intersects(r)) {
                occupied.push(r);
                labels.push((r, if i == 3 { BG } else { color }, label));
                break;
            }
        }
    }
    for (r, color, label) in labels {
        painter.rect_filled(r, 3., color);
        painter.galley(r.min + vec2(5., 2.), label, Color32::WHITE);
    }
    dot(a);
    dot(b);
}

#[test]
fn wrapped_caption_keeps_measurements_inside_a_short_viewport() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(150., 125.));
        let reading = Reading {
            between: Some([V::ZERO, V::ONE]),
            text: "Between the clicked points".into(),
            ..Default::default()
        };
        assert!(rect.contains_rect(panel(ui.painter(), rect, &reading, [1.; 3], false)));
    });
    output.textures_delta.clear();
}
